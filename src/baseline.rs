use crate::diagnostic::Diagnostic;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

/// Current schema version for serialized [`Baseline`] files.
pub const BASELINE_VERSION: u32 = 1;

/// Single fingerprinted diagnostic entry stored inside a [`Baseline`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BaselineEntry {
    /// Forward-slash normalized path relative to the project root.
    pub path: String,
    /// Canonical rule identifier (e.g. `"swift/force-try"`).
    pub rule: String,
    /// Diagnostic message text used to match across line shifts.
    pub message: String,
    /// Number of baselined occurrences with this `(path, rule, message)` tuple.
    pub count: usize,
}

/// Snapshot of accepted diagnostics used for ratcheting checks over time.
///
/// Fingerprints are keyed by `(rel_path, rule, message)` with multiplicity
/// counts so benign line shifts do not invalidate the baseline while newly
/// introduced duplicate occurrences are still reported.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Baseline {
    /// Format version for forward compatibility.
    #[serde(default = "default_version")]
    pub version: u32,
    /// Sorted list of baselined diagnostic fingerprints and their counts.
    #[serde(default)]
    pub entries: Vec<BaselineEntry>,
}

fn default_version() -> u32 {
    BASELINE_VERSION
}

impl Default for Baseline {
    fn default() -> Self {
        Self {
            version: BASELINE_VERSION,
            entries: Vec::new(),
        }
    }
}

fn normalize_rel_path(path: &Path, root: &Path) -> String {
    let stripped = path.strip_prefix(root).unwrap_or(path);
    let raw = stripped.to_string_lossy().replace('\\', "/");
    raw.strip_prefix("./").unwrap_or(&raw).to_string()
}

fn write_atomic(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent).map_err(|e| {
                format!(
                    "failed to create parent directory {}: {}",
                    parent.display(),
                    e
                )
            })?;
        }
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("valint-baseline.json");
    let tmp_name = format!(".{}.tmp.{}", file_name, std::process::id());
    let tmp_path = match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.join(tmp_name),
        _ => PathBuf::from(tmp_name),
    };
    fs::write(&tmp_path, content).map_err(|e| {
        format!(
            "failed to write temporary baseline {}: {}",
            tmp_path.display(),
            e
        )
    })?;
    if let Err(e) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(format!(
            "failed to persist baseline {}: {}",
            path.display(),
            e
        ));
    }
    Ok(())
}

impl Baseline {
    /// Builds a deterministic [`Baseline`] from a slice of diagnostics.
    pub fn from_diagnostics(root: &Path, diagnostics: &[Diagnostic]) -> Self {
        let mut counts: BTreeMap<(String, String, String), usize> = BTreeMap::new();
        for d in diagnostics {
            let rel = normalize_rel_path(&d.path, root);
            *counts
                .entry((rel, d.rule.clone(), d.message.clone()))
                .or_insert(0) += 1;
        }
        let entries = counts
            .into_iter()
            .map(|((path, rule, message), count)| BaselineEntry {
                path,
                rule,
                message,
                count,
            })
            .collect();
        Self {
            version: BASELINE_VERSION,
            entries,
        }
    }

    /// Loads a [`Baseline`] JSON file from `path`.
    pub fn load(path: &Path) -> Result<Self, String> {
        let raw = fs::read_to_string(path)
            .map_err(|e| format!("failed to read baseline {}: {}", path.display(), e))?;
        serde_json::from_str(&raw)
            .map_err(|e| format!("invalid baseline JSON in {}: {}", path.display(), e))
    }

    /// Saves this [`Baseline`] to `path` as pretty-printed JSON.
    pub fn save(&self, path: &Path) -> Result<(), String> {
        let json = serde_json::to_string_pretty(self)
            .map_err(|e| format!("failed to serialize baseline: {}", e))?
            + "\n";
        write_atomic(path, &json)
    }

    /// Filters out diagnostics matched by this baseline.
    ///
    /// Returns `(remaining, suppressed_count)`. Each baselined entry suppresses
    /// at most `entry.count` matching diagnostics so additional identical
    /// findings are still reported.
    pub fn filter(&self, root: &Path, diagnostics: &[Diagnostic]) -> (Vec<Diagnostic>, usize) {
        let mut remaining_counts: HashMap<(String, String, String), usize> =
            HashMap::with_capacity(self.entries.len());
        for entry in &self.entries {
            *remaining_counts
                .entry((
                    entry.path.clone(),
                    entry.rule.clone(),
                    entry.message.clone(),
                ))
                .or_insert(0) += entry.count;
        }

        let mut remaining = Vec::with_capacity(diagnostics.len());
        let mut suppressed = 0usize;

        for d in diagnostics {
            let rel = normalize_rel_path(&d.path, root);
            let key = (rel, d.rule.clone(), d.message.clone());
            if let Some(count) = remaining_counts.get_mut(&key) {
                if *count > 0 {
                    *count -= 1;
                    suppressed += 1;
                    continue;
                }
            }
            remaining.push(d.clone());
        }

        (remaining, suppressed)
    }

    /// Returns the total number of diagnostic occurrences recorded in this baseline.
    pub fn total_count(&self) -> usize {
        self.entries.iter().map(|e| e.count).sum()
    }

    /// Returns `true` if the baseline contains no recorded occurrences.
    pub fn is_empty(&self) -> bool {
        self.entries.iter().all(|e| e.count == 0)
    }
}
