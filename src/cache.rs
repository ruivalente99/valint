use crate::diagnostic::{Category, Diagnostic};
use crate::files::{compile_globs, discover_swift_files, rel_string};
use crate::{CheckOptions, CheckReport, ValintEngine};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Instant, UNIX_EPOCH};

/// Default filename for the incremental lint cache.
pub const CACHE_FILE_NAME: &str = ".valintcache";

/// Current schema version for serialized [`LintCache`] files.
pub const CACHE_VERSION: u32 = 1;

/// Cached metadata and diagnostics for a single Swift source file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileCacheEntry {
    /// File modification time seconds since `UNIX_EPOCH`.
    pub mtime_secs: u64,
    /// File modification time sub-second nanoseconds.
    pub mtime_nanos: u32,
    /// File size in bytes.
    pub size: u64,
    /// FNV-1a 64-bit hash of the file's raw contents.
    pub content_hash: u64,
    /// Diagnostics emitted for this file on its last scan.
    pub diagnostics: Vec<Diagnostic>,
}

/// On-disk incremental lint cache persisted as JSON.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LintCache {
    /// Cache format version.
    #[serde(default = "default_version")]
    pub version: u32,
    /// Global fingerprint covering `valint` version, config, catalogs, spec files, and active categories.
    pub global_fingerprint: u64,
    /// Per-file cached entries keyed by root-relative forward-slash path.
    #[serde(default)]
    pub files: BTreeMap<String, FileCacheEntry>,
    /// Diagnostics not tied to a discovered Swift file (e.g. `.xcstrings` or `spec` findings).
    #[serde(default)]
    pub global_diagnostics: Vec<Diagnostic>,
    /// `true` once a full run has populated `global_diagnostics`.
    #[serde(default)]
    pub has_global_diagnostics: bool,
}

fn default_version() -> u32 {
    CACHE_VERSION
}

/// Cache hit/miss statistics returned by [`check_with_cache`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheStats {
    /// Number of candidate Swift files satisfied from the cache without re-scanning.
    pub hits: usize,
    /// Number of candidate Swift files re-scanned during this run.
    pub misses: usize,
    /// `true` when the cache was absent, unreadable, or invalidated by a global fingerprint change.
    pub invalidated: bool,
}

impl LintCache {
    /// Creates an empty [`LintCache`] stamped with `global_fingerprint`.
    pub fn new(global_fingerprint: u64) -> Self {
        Self {
            version: CACHE_VERSION,
            global_fingerprint,
            files: BTreeMap::new(),
            global_diagnostics: Vec::new(),
            has_global_diagnostics: false,
        }
    }

    /// Loads a [`LintCache`] JSON file from `path`.
    pub fn load(path: &Path) -> Result<Self, String> {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("failed to read cache {}: {}", path.display(), e))?;
        let cache: Self = serde_json::from_str(&raw)
            .map_err(|e| format!("invalid cache JSON in {}: {}", path.display(), e))?;
        if cache.version != CACHE_VERSION {
            return Err(format!(
                "cache version mismatch: expected {}, found {}",
                CACHE_VERSION, cache.version
            ));
        }
        Ok(cache)
    }

    /// Atomically persists this [`LintCache`] to `path` as JSON.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent).map_err(|e| {
                    format!(
                        "failed to create cache parent directory {}: {}",
                        parent.display(),
                        e
                    )
                })?;
            }
        }
        let json =
            serde_json::to_string(self).map_err(|e| format!("failed to serialize cache: {}", e))?;
        let file_name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(CACHE_FILE_NAME);
        let tmp_name = format!(".{}.tmp.{}", file_name, std::process::id());
        let tmp_path = match path.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => parent.join(tmp_name),
            _ => PathBuf::from(tmp_name),
        };
        fs::write(&tmp_path, json).map_err(|e| {
            format!(
                "failed to write temporary cache {}: {}",
                tmp_path.display(),
                e
            )
        })?;
        if let Err(e) = fs::rename(&tmp_path, path) {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("failed to persist cache {}: {}", path.display(), e));
        }
        Ok(())
    }
}

/// Computes the 64-bit FNV-1a hash of `bytes`.
pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

fn hash_bytes(hash: &mut u64, bytes: &[u8]) {
    let len = (bytes.len() as u64).to_le_bytes();
    for b in len.iter().chain(bytes.iter()) {
        *hash ^= u64::from(*b);
        *hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
}

fn hash_file_state(hash: &mut u64, label: &str, path: &Path) {
    hash_bytes(hash, label.as_bytes());
    match fs::read(path) {
        Ok(bytes) => {
            hash_bytes(hash, &[1]);
            hash_bytes(hash, &bytes);
        }
        Err(_) => {
            hash_bytes(hash, &[0]);
        }
    }
}

/// Computes the global cache fingerprint for an engine and active check options.
pub fn compute_global_fingerprint(engine: &ValintEngine, opts: &CheckOptions) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;

    hash_bytes(&mut hash, b"valint-version");
    hash_bytes(&mut hash, env!("CARGO_PKG_VERSION").as_bytes());

    hash_bytes(&mut hash, b"root");
    hash_bytes(&mut hash, engine.root.to_string_lossy().as_bytes());

    hash_bytes(&mut hash, b"categories");
    for &cat in Category::ALL {
        if opts.includes(cat) {
            hash_bytes(&mut hash, cat.as_str().as_bytes());
        }
    }

    hash_bytes(&mut hash, b"config-file");
    if let Some(ref cfg_path) = engine.config_path {
        hash_file_state(&mut hash, &cfg_path.to_string_lossy(), cfg_path);
    } else {
        hash_file_state(
            &mut hash,
            crate::CONFIG_FILE_NAME,
            &engine.root.join(crate::CONFIG_FILE_NAME),
        );
    }

    hash_bytes(&mut hash, b"config-struct");
    if let Ok(serialized) = serde_json::to_vec(&engine.config) {
        hash_bytes(&mut hash, &serialized);
    }

    hash_bytes(&mut hash, b"catalogs");
    for cat in &engine.config.i18n.catalogs {
        let p = engine.root.join(&cat.path);
        hash_file_state(&mut hash, &cat.path, &p);
    }

    hash_bytes(&mut hash, b"spec");
    if let Some(ref spec_file) = engine.config.spec.spec_file {
        hash_file_state(&mut hash, spec_file, &engine.root.join(spec_file));
    } else {
        hash_bytes(&mut hash, b"<no-spec>");
    }
    if let Some(ref pbxproj_file) = engine.config.spec.pbxproj_file {
        hash_file_state(&mut hash, pbxproj_file, &engine.root.join(pbxproj_file));
    } else {
        hash_bytes(&mut hash, b"<no-pbxproj>");
    }

    hash
}

fn collect_candidate_dirs(engine: &ValintEngine, opts: &CheckOptions) -> Vec<String> {
    if !opts.extra_paths.is_empty() {
        return opts.extra_paths.clone();
    }
    let mut dirs: Vec<String> = Vec::new();
    let mut push = |items: &[String]| {
        for item in items {
            if !dirs.contains(item) {
                dirs.push(item.clone());
            }
        }
    };
    push(&engine.config.project.sources);
    push(&engine.config.project.tests);
    push(&engine.config.design.paths);
    push(&engine.config.design.tint_only_paths);
    push(&engine.config.strings.ui_paths);
    push(&engine.config.strings.comment_paths);
    push(&engine.config.logs.paths);
    push(&engine.config.swift.paths);
    push(&engine.config.numbers.paths);
    push(&engine.config.tests.paths);
    push(&engine.config.a11y.paths);
    dirs
}

fn file_mtime_and_size(path: &Path) -> Option<(u64, u32, u64)> {
    let meta = fs::metadata(path).ok()?;
    let dur = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .unwrap_or_default();
    Some((dur.as_secs(), dur.subsec_nanos(), meta.len()))
}

fn sort_diagnostics(diagnostics: &mut [Diagnostic]) {
    diagnostics.sort_by(|a, b| {
        a.path
            .cmp(&b.path)
            .then_with(|| a.line.cmp(&b.line))
            .then_with(|| a.col.cmp(&b.col))
            .then_with(|| a.rule.cmp(&b.rule))
    });
}

fn normalized_rel(path: &Path, root: &Path) -> String {
    let rel = rel_string(path, root);
    rel.strip_prefix("./").unwrap_or(&rel).to_string()
}

/// Runs `engine.check(opts)` with incremental on-disk caching at `cache_path`.
///
/// Unchanged files (matching `(mtime, size)` or FNV-1a 64-bit content hash)
/// reuse their cached diagnostics whenever the global fingerprint matches.
/// If any file is dirty and cross-file checkers (`i18n` with catalogs or `spec`
/// with configured files) are enabled on a full run, a full refresh is executed
/// to keep cross-file findings exact.
pub fn check_with_cache(
    engine: &ValintEngine,
    opts: &CheckOptions,
    cache_path: &Path,
) -> Result<(CheckReport, CacheStats), String> {
    let start = Instant::now();
    let global_fp = compute_global_fingerprint(engine, opts);

    let (mut cache, invalidated) = match LintCache::load(cache_path) {
        Ok(existing) if existing.global_fingerprint == global_fp => (existing, false),
        _ => (LintCache::new(global_fp), true),
    };

    let dirs = collect_candidate_dirs(engine, opts);
    let exclude = compile_globs(&engine.config.project.exclude);
    let discovered = discover_swift_files(&engine.root, &dirs, &exclude);

    struct FileProbe {
        rel: String,
        mtime_secs: u64,
        mtime_nanos: u32,
        size: u64,
        content_hash: u64,
        hit: bool,
    }

    let probes: Vec<FileProbe> = discovered
        .par_iter()
        .filter_map(|abs_path| {
            let rel = normalized_rel(abs_path, &engine.root);
            let (mtime_secs, mtime_nanos, size) = file_mtime_and_size(abs_path)?;
            if !invalidated {
                if let Some(entry) = cache.files.get(&rel) {
                    if entry.mtime_secs == mtime_secs
                        && entry.mtime_nanos == mtime_nanos
                        && entry.size == size
                    {
                        return Some(FileProbe {
                            rel,
                            mtime_secs,
                            mtime_nanos,
                            size,
                            content_hash: entry.content_hash,
                            hit: true,
                        });
                    }
                    let bytes = fs::read(abs_path).ok()?;
                    let content_hash = fnv1a64(&bytes);
                    if entry.content_hash == content_hash {
                        return Some(FileProbe {
                            rel,
                            mtime_secs,
                            mtime_nanos,
                            size,
                            content_hash,
                            hit: true,
                        });
                    }
                    return Some(FileProbe {
                        rel,
                        mtime_secs,
                        mtime_nanos,
                        size,
                        content_hash,
                        hit: false,
                    });
                }
            }
            let bytes = fs::read(abs_path).ok()?;
            let content_hash = fnv1a64(&bytes);
            Some(FileProbe {
                rel,
                mtime_secs,
                mtime_nanos,
                size,
                content_hash,
                hit: false,
            })
        })
        .collect();

    let discovered_set: HashSet<&str> = probes.iter().map(|p| p.rel.as_str()).collect();
    let dirty_paths: Vec<String> = probes
        .iter()
        .filter(|p| !p.hit)
        .map(|p| p.rel.clone())
        .collect();

    let hits = probes.len() - dirty_paths.len();
    let misses = dirty_paths.len();
    let stats = CacheStats {
        hits,
        misses,
        invalidated,
    };

    let is_full_run = opts.extra_paths.is_empty();
    let i18n_needs_refresh = opts.includes(Category::I18n)
        && engine.config.is_category_enabled(Category::I18n)
        && !engine.config.i18n.catalogs.is_empty();
    let spec_needs_refresh = opts.includes(Category::Spec)
        && engine.config.is_category_enabled(Category::Spec)
        && (engine.config.spec.spec_file.is_some() || engine.config.spec.pbxproj_file.is_some());
    let cross_file_active = i18n_needs_refresh || spec_needs_refresh;
    let files_deleted = is_full_run
        && cache
            .files
            .keys()
            .any(|k| !discovered_set.contains(k.as_str()));
    let needs_global_refresh =
        is_full_run && cross_file_active && (!cache.has_global_diagnostics || files_deleted);

    if dirty_paths.is_empty() && !invalidated && !needs_global_refresh {
        // Refresh mtime/size for any content-hash hits so subsequent runs skip reading.
        let mut metadata_updated = false;
        for p in &probes {
            if let Some(entry) = cache.files.get_mut(&p.rel) {
                if entry.mtime_secs != p.mtime_secs
                    || entry.mtime_nanos != p.mtime_nanos
                    || entry.size != p.size
                {
                    entry.mtime_secs = p.mtime_secs;
                    entry.mtime_nanos = p.mtime_nanos;
                    entry.size = p.size;
                    metadata_updated = true;
                }
            }
        }
        if is_full_run {
            let before = cache.files.len();
            cache
                .files
                .retain(|rel, _| discovered_set.contains(rel.as_str()));
            if cache.files.len() != before {
                metadata_updated = true;
            }
        }

        let mut diagnostics = Vec::new();
        for p in &probes {
            if let Some(entry) = cache.files.get(&p.rel) {
                diagnostics.extend(entry.diagnostics.iter().cloned());
            }
        }
        if is_full_run {
            diagnostics.extend(cache.global_diagnostics.iter().cloned());
        }
        sort_diagnostics(&mut diagnostics);

        if metadata_updated {
            cache.save(cache_path)?;
        }

        return Ok((
            CheckReport {
                diagnostics,
                files_scanned: probes.len(),
                elapsed: start.elapsed(),
            },
            stats,
        ));
    }

    let do_full_refresh = is_full_run
        && (invalidated
            || (cross_file_active
                && (!dirty_paths.is_empty() || files_deleted || !cache.has_global_diagnostics)));

    let fresh_report = if do_full_refresh {
        engine.check(opts)
    } else if dirty_paths.is_empty() {
        CheckReport {
            diagnostics: Vec::new(),
            files_scanned: 0,
            elapsed: start.elapsed(),
        }
    } else {
        let mut dirty_opts = opts.clone();
        dirty_opts.extra_paths = dirty_paths.clone();
        engine.check(&dirty_opts)
    };

    if do_full_refresh {
        let mut by_file: BTreeMap<String, Vec<Diagnostic>> = BTreeMap::new();
        let mut global_diags = Vec::new();
        for d in fresh_report.diagnostics {
            let rel = normalized_rel(&d.path, &engine.root);
            if discovered_set.contains(rel.as_str()) {
                by_file.entry(rel).or_default().push(d);
            } else {
                global_diags.push(d);
            }
        }

        let mut new_files = BTreeMap::new();
        for p in &probes {
            let diags = by_file.remove(&p.rel).unwrap_or_default();
            new_files.insert(
                p.rel.clone(),
                FileCacheEntry {
                    mtime_secs: p.mtime_secs,
                    mtime_nanos: p.mtime_nanos,
                    size: p.size,
                    content_hash: p.content_hash,
                    diagnostics: diags,
                },
            );
        }
        cache.global_fingerprint = global_fp;
        cache.files = new_files;
        cache.global_diagnostics = global_diags;
        cache.has_global_diagnostics = true;
        cache.save(cache_path)?;

        let mut diagnostics = Vec::new();
        for p in &probes {
            if let Some(entry) = cache.files.get(&p.rel) {
                diagnostics.extend(entry.diagnostics.iter().cloned());
            }
        }
        diagnostics.extend(cache.global_diagnostics.iter().cloned());
        sort_diagnostics(&mut diagnostics);

        return Ok((
            CheckReport {
                diagnostics,
                files_scanned: probes.len(),
                elapsed: start.elapsed(),
            },
            stats,
        ));
    }

    // Incremental dirty-only merge
    let dirty_set: HashSet<&str> = dirty_paths.iter().map(String::as_str).collect();
    let mut fresh_by_file: BTreeMap<String, Vec<Diagnostic>> = BTreeMap::new();
    let mut fresh_global = Vec::new();
    for d in fresh_report.diagnostics {
        let rel = normalized_rel(&d.path, &engine.root);
        if dirty_set.contains(rel.as_str()) {
            fresh_by_file.entry(rel).or_default().push(d);
        } else {
            fresh_global.push(d);
        }
    }

    for p in &probes {
        if !p.hit {
            let diags = fresh_by_file.remove(&p.rel).unwrap_or_default();
            cache.files.insert(
                p.rel.clone(),
                FileCacheEntry {
                    mtime_secs: p.mtime_secs,
                    mtime_nanos: p.mtime_nanos,
                    size: p.size,
                    content_hash: p.content_hash,
                    diagnostics: diags,
                },
            );
        } else if let Some(entry) = cache.files.get_mut(&p.rel) {
            entry.mtime_secs = p.mtime_secs;
            entry.mtime_nanos = p.mtime_nanos;
            entry.size = p.size;
        }
    }

    if is_full_run {
        cache
            .files
            .retain(|rel, _| discovered_set.contains(rel.as_str()));
        if !fresh_global.is_empty() || invalidated {
            cache.global_diagnostics = fresh_global;
        }
    }

    cache.global_fingerprint = global_fp;
    cache.save(cache_path)?;

    let mut diagnostics = Vec::new();
    for p in &probes {
        if let Some(entry) = cache.files.get(&p.rel) {
            diagnostics.extend(entry.diagnostics.iter().cloned());
        }
    }
    if is_full_run {
        diagnostics.extend(cache.global_diagnostics.iter().cloned());
    }
    sort_diagnostics(&mut diagnostics);

    Ok((
        CheckReport {
            diagnostics,
            files_scanned: probes.len(),
            elapsed: start.elapsed(),
        },
        stats,
    ))
}
