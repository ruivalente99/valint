use crate::config::Config;
use crate::diagnostic::{Category, Diagnostic, Severity};
use crate::lang::has_portuguese_accents;
use crate::lexer::{lex_swift, SwiftFile, TokenKind};
use rayon::prelude::*;
use regex::Regex;
use serde::Serialize;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;

pub const SLOT: char = '\x00';

pub fn normalize_format(value: &str) -> String {
    static PLACEHOLDER_RE: OnceLock<Regex> = OnceLock::new();
    let placeholder_re = PLACEHOLDER_RE.get_or_init(|| {
        Regex::new(r"%(?:\d+\$)?[-+ 0#]*[\d.]*(?:ll|l|h|z|q)?[@dioufFeEgGxXscap]").unwrap()
    });

    // Replace Swift interpolations \(...) handling nested parens first
    let no_interp: std::borrow::Cow<'_, str> = if value.contains("\\(") {
        let mut s = String::with_capacity(value.len());
        let chars: Vec<char> = value.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            if chars[i] == '\\' && i + 1 < chars.len() && chars[i + 1] == '(' {
                let mut depth = 1usize;
                let mut j = i + 2;
                while j < chars.len() && depth > 0 {
                    if chars[j] == '(' {
                        depth += 1;
                    } else if chars[j] == ')' {
                        depth -= 1;
                    }
                    j += 1;
                }
                s.push(SLOT);
                i = j;
                continue;
            }
            s.push(chars[i]);
            i += 1;
        }
        std::borrow::Cow::Owned(s)
    } else {
        std::borrow::Cow::Borrowed(value)
    };

    if !no_interp.contains('%') {
        return no_interp.into_owned();
    }

    // Replace printf placeholders while preserving escaped %%
    let mut out = String::with_capacity(no_interp.len());
    let bytes = no_interp.as_bytes();
    let mut pos = 0;
    while pos < no_interp.len() {
        if bytes[pos] == b'%' {
            if pos + 1 < no_interp.len() && bytes[pos + 1] == b'%' {
                out.push_str("%%");
                pos += 2;
                continue;
            }
            if let Some(m) = placeholder_re.find(&no_interp[pos..]) {
                if m.start() == 0 {
                    out.push(SLOT);
                    pos += m.end();
                    continue;
                }
            }
        }
        let ch = no_interp[pos..].chars().next().unwrap();
        out.push(ch);
        pos += ch.len_utf8();
    }
    out
}

fn format_spec_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"%(?:\d+\$)?(?:@|lld|ld|d|f)").unwrap())
}

fn placeholder_list(value: &str) -> Vec<String> {
    let stripped = value.replace("%%", "");
    let mut list: Vec<String> = format_spec_re()
        .find_iter(&stripped)
        .map(|m| {
            // Normalize positional prefix %1$@ vs %@ for parity count
            let s = m.as_str();
            if let Some(idx) = s.find('$') {
                format!("%{}", &s[idx + 1..])
            } else {
                s.to_string()
            }
        })
        .collect();
    list.sort();
    list
}

fn has_localization(entry: &Value, lang: &str) -> bool {
    let Some(loc) = entry.get("localizations").and_then(|l| l.get(lang)) else {
        return false;
    };
    let has_value = loc
        .get("stringUnit")
        .and_then(|s| s.get("value"))
        .and_then(Value::as_str)
        .is_some_and(|v| !v.is_empty());
    let has_variations = loc.get("variations").is_some_and(|v| !v.is_null());
    has_value || has_variations
}

fn escape_swift_literal(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

/// Loads only the normalized catalog keys from configured `.xcstrings` files (used by `strings` / `a11y`).
pub fn load_catalog_keys(root: &Path, config: &Config) -> HashSet<String> {
    let mut catalog_keys = HashSet::new();
    for cat in &config.i18n.catalogs {
        if let Ok(text) = fs::read_to_string(root.join(&cat.path)) {
            if let Ok(json) = serde_json::from_str::<Value>(&text) {
                if let Some(strings) = json.get("strings").and_then(Value::as_object) {
                    for k in strings.keys() {
                        catalog_keys.insert(normalize_format(k));
                    }
                }
            }
        }
    }
    catalog_keys
}

struct KeyRefCheck {
    catalog_path: PathBuf,
    key: String,
    check_stale: bool,
    check_orphan: bool,
    found: AtomicBool,
}

/// Preloaded `.xcstrings` catalog state supporting lock-free parallel Swift reference tracking.
pub struct CatalogState {
    pub catalog_keys: HashSet<String>,
    static_diags: Vec<Diagnostic>,
    ref_checks: Vec<KeyRefCheck>,
    lookup: HashMap<String, Vec<usize>>,
    sev_stale: Severity,
    sev_orphan: Severity,
}

impl CatalogState {
    /// Loads catalogs upfront, runs all catalog-only i18n checks (when `run_i18n` is true),
    /// and prepares lock-free lookup structures for stale/orphan reference tracking.
    pub fn load(root: &Path, config: &Config, run_i18n: bool) -> Self {
        let sev_stale = config.severity_for("i18n/stale-live-key", Category::I18n);
        let sev_orphan = config.severity_for("i18n/orphan-key", Category::I18n);

        if !run_i18n
            || !config.is_category_enabled(Category::I18n)
            || config.i18n.catalogs.is_empty()
        {
            let catalog_keys = if config.is_category_enabled(Category::Strings)
                || config.is_category_enabled(Category::A11y)
            {
                load_catalog_keys(root, config)
            } else {
                HashSet::new()
            };
            return Self {
                catalog_keys,
                static_diags: Vec::new(),
                ref_checks: Vec::new(),
                lookup: HashMap::new(),
                sev_stale,
                sev_orphan,
            };
        }

        let sev_missing_file = config.severity_for("i18n/catalog-missing", Category::I18n);
        let sev_invalid = config.severity_for("i18n/catalog-invalid-json", Category::I18n);
        let sev_missing_tr = config.severity_for("i18n/missing-translation", Category::I18n);
        let sev_untranslated = config.severity_for("i18n/untranslated-state", Category::I18n);
        let sev_bleed = config.severity_for("i18n/language-bleed", Category::I18n);
        let sev_odd_pct = config.severity_for("i18n/odd-percent", Category::I18n);
        let sev_placeholder = config.severity_for("i18n/placeholder-mismatch", Category::I18n);

        let allowlist: HashSet<&str> = config.i18n.allowlist.iter().map(String::as_str).collect();
        let forbid_accents: HashSet<String> = config
            .i18n
            .forbid_accents_in
            .iter()
            .map(|s| s.to_ascii_lowercase())
            .collect();

        let mut catalog_keys = HashSet::new();
        let mut static_diags = Vec::new();
        let mut ref_checks = Vec::new();
        let mut lookup: HashMap<String, Vec<usize>> = HashMap::new();

        for cat in &config.i18n.catalogs {
            let path = root.join(&cat.path);
            if !path.is_file() {
                if sev_missing_file != Severity::Off {
                    static_diags.push(Diagnostic::new(
                        &path,
                        1,
                        1,
                        "i18n/catalog-missing",
                        Category::I18n,
                        sev_missing_file,
                        format!("catalog not found: {}", cat.path),
                    ));
                }
                continue;
            }

            let text = match fs::read_to_string(&path) {
                Ok(t) => t,
                Err(e) => {
                    if sev_invalid != Severity::Off {
                        static_diags.push(Diagnostic::new(
                            &path,
                            1,
                            1,
                            "i18n/catalog-invalid-json",
                            Category::I18n,
                            sev_invalid,
                            format!("could not read catalog: {}", e),
                        ));
                    }
                    continue;
                }
            };

            let json: Value = match serde_json::from_str(&text) {
                Ok(v) => v,
                Err(e) => {
                    if sev_invalid != Severity::Off {
                        static_diags.push(Diagnostic::new(
                            &path,
                            e.line(),
                            e.column(),
                            "i18n/catalog-invalid-json",
                            Category::I18n,
                            sev_invalid,
                            e.to_string(),
                        ));
                    }
                    continue;
                }
            };

            let Some(strings) = json.get("strings").and_then(Value::as_object) else {
                continue;
            };

            for (k, v) in strings {
                catalog_keys.insert(normalize_format(k));
                if k.trim().is_empty() {
                    continue;
                }

                // Missing translations for required languages
                if sev_missing_tr != Severity::Off {
                    for lang in &config.i18n.languages {
                        if !has_localization(v, lang) {
                            static_diags.push(Diagnostic::new(
                                &path,
                                1,
                                1,
                                "i18n/missing-translation",
                                Category::I18n,
                                sev_missing_tr,
                                format!("missing `{}` translation for \"{}\"", lang, k),
                            ));
                        }
                    }
                }

                let is_format_key = format_spec_re().is_match(k);
                let key_placeholders = if config.i18n.check_placeholder_parity && is_format_key {
                    Some(placeholder_list(k))
                } else {
                    None
                };

                if let Some(locs) = v.get("localizations").and_then(Value::as_object) {
                    for (lang, loc) in locs {
                        if let Some(su) = loc.get("stringUnit").and_then(Value::as_object) {
                            if sev_untranslated != Severity::Off
                                && su.get("state").and_then(Value::as_str) == Some("new")
                            {
                                static_diags.push(Diagnostic::new(
                                    &path,
                                    1,
                                    1,
                                    "i18n/untranslated-state",
                                    Category::I18n,
                                    sev_untranslated,
                                    format!("key \"{}\" ({}) still has state=\"new\"", k, lang),
                                ));
                            }

                            if let Some(val) = su.get("value").and_then(Value::as_str) {
                                if sev_bleed != Severity::Off
                                    && !val.is_empty()
                                    && forbid_accents.contains(&lang.to_ascii_lowercase())
                                    && !allowlist.contains(val)
                                    && has_portuguese_accents(val)
                                {
                                    static_diags.push(Diagnostic::new(
                                        &path,
                                        1,
                                        1,
                                        "i18n/language-bleed",
                                        Category::I18n,
                                        sev_bleed,
                                        format!(
                                            "{} value for \"{}\" contains non-English accents: \"{}\"",
                                            lang, k, val
                                        ),
                                    ));
                                }

                                if sev_placeholder != Severity::Off {
                                    if let Some(ref kp) = key_placeholders {
                                        let vp = placeholder_list(val);
                                        if &vp != kp {
                                            static_diags.push(Diagnostic::new(
                                                &path,
                                                1,
                                                1,
                                                "i18n/placeholder-mismatch",
                                                Category::I18n,
                                                sev_placeholder,
                                                format!(
                                                    "placeholder mismatch for \"{}\" ({}): key {:?} vs value {:?}",
                                                    k, lang, kp, vp
                                                ),
                                            ));
                                        }
                                    }
                                }
                            }
                        }
                    }
                }

                if cat.check_stale && is_format_key && sev_odd_pct != Severity::Off {
                    let without_specs = format_spec_re().replace_all(k, "");
                    let pct_count = without_specs.matches('%').count();
                    if pct_count % 2 == 1 {
                        static_diags.push(Diagnostic::new(
                            &path,
                            1,
                            1,
                            "i18n/odd-percent",
                            Category::I18n,
                            sev_odd_pct,
                            format!("unresolvable format key (odd literal %): \"{}\"", k),
                        ));
                    }
                }

                if (cat.check_stale || cat.check_orphans) && !is_format_key {
                    let check_stale = cat.check_stale
                        && sev_stale != Severity::Off
                        && v.get("extractionState").and_then(Value::as_str) == Some("stale");
                    let check_orphan = cat.check_orphans && sev_orphan != Severity::Off;
                    if check_stale || check_orphan {
                        let idx = ref_checks.len();
                        let escaped = escape_swift_literal(k);
                        lookup.entry(k.clone()).or_default().push(idx);
                        if escaped != *k {
                            lookup.entry(escaped).or_default().push(idx);
                        }
                        ref_checks.push(KeyRefCheck {
                            catalog_path: path.clone(),
                            key: k.clone(),
                            check_stale,
                            check_orphan,
                            found: AtomicBool::new(false),
                        });
                    }
                }
            }
        }

        Self {
            catalog_keys,
            static_diags,
            ref_checks,
            lookup,
            sev_stale,
            sev_orphan,
        }
    }

    pub fn needs_source_scan(&self) -> bool {
        !self.ref_checks.is_empty()
    }

    /// Lock-free recording of catalog key references found in a single Swift file.
    pub fn record_file_references(&self, file: &SwiftFile) {
        if self.ref_checks.is_empty() {
            return;
        }
        for tok in &file.tokens {
            if tok.kind == TokenKind::StringSegment {
                let text = file.token_text(tok);
                if let Some(indices) = self.lookup.get(text) {
                    for &idx in indices {
                        if !self.ref_checks[idx].found.load(Ordering::Relaxed) {
                            self.ref_checks[idx].found.store(true, Ordering::Relaxed);
                        }
                    }
                }
            }
        }
    }

    /// Consumes the state after parallel scanning and returns all `i18n` diagnostics.
    pub fn finish(mut self) -> Vec<Diagnostic> {
        for item in self.ref_checks {
            let quoted = item.found.load(Ordering::Relaxed);
            if item.check_stale && quoted {
                self.static_diags.push(
                    Diagnostic::new(
                        &item.catalog_path,
                        1,
                        1,
                        "i18n/stale-live-key",
                        Category::I18n,
                        self.sev_stale,
                        format!("stale marker on live key \"{}\"", item.key),
                    )
                    .with_hint("Run `valint fix` to strip stale markers"),
                );
            }
            if item.check_orphan && !quoted {
                self.static_diags.push(Diagnostic::new(
                    &item.catalog_path,
                    1,
                    1,
                    "i18n/orphan-key",
                    Category::I18n,
                    self.sev_orphan,
                    format!(
                        "catalog key \"{}\" is not referenced directly in source files",
                        item.key
                    ),
                ));
            }
        }
        self.static_diags
    }
}

pub fn check(
    root: &Path,
    config: &Config,
    source_files: &[&SwiftFile],
) -> (Vec<Diagnostic>, HashSet<String>) {
    let state = CatalogState::load(root, config, true);
    if state.needs_source_scan() {
        for file in source_files {
            state.record_file_references(file);
        }
    }
    let catalog_keys = state.catalog_keys.clone();
    let diags = state.finish();
    (diags, catalog_keys)
}

#[derive(Debug, Default, Clone)]
pub struct FixStats {
    pub path: String,
    pub removed_comments: usize,
    pub removed_stale: usize,
    pub synced_twins: usize,
}

fn convert_lld_to_at(s: &str) -> String {
    static LLD_RE: OnceLock<Regex> = OnceLock::new();
    LLD_RE
        .get_or_init(|| Regex::new(r"%(?:\d+\$)?lld").unwrap())
        .replace_all(s, |caps: &regex::Captures| caps[0].replace("lld", "@"))
        .to_string()
}

fn extract_other_or_unit(loc: &Value) -> Option<String> {
    if let Some(val) = loc
        .get("stringUnit")
        .and_then(|s| s.get("value"))
        .and_then(Value::as_str)
    {
        if !val.is_empty() {
            return Some(convert_lld_to_at(val));
        }
    }
    if let Some(val) = loc
        .get("variations")
        .and_then(|v| v.get("plural"))
        .and_then(|p| p.get("other"))
        .and_then(|o| o.get("stringUnit"))
        .and_then(|s| s.get("value"))
        .and_then(Value::as_str)
    {
        if !val.is_empty() {
            return Some(convert_lld_to_at(val));
        }
    }
    None
}

/// Xcode-compatible JSON formatter: 2-space indent, `" : "` key-value separator.
struct XcodeJsonFormatter {
    depth: usize,
    has_value: bool,
}

impl XcodeJsonFormatter {
    fn new() -> Self {
        Self {
            depth: 0,
            has_value: false,
        }
    }

    fn write_indent<W: ?Sized + std::io::Write>(&self, writer: &mut W) -> std::io::Result<()> {
        for _ in 0..self.depth {
            writer.write_all(b"  ")?;
        }
        Ok(())
    }
}

impl serde_json::ser::Formatter for XcodeJsonFormatter {
    fn begin_array<W: ?Sized + std::io::Write>(&mut self, writer: &mut W) -> std::io::Result<()> {
        self.depth += 1;
        self.has_value = false;
        writer.write_all(b"[")
    }

    fn end_array<W: ?Sized + std::io::Write>(&mut self, writer: &mut W) -> std::io::Result<()> {
        self.depth -= 1;
        if self.has_value {
            writer.write_all(b"\n")?;
            self.write_indent(writer)?;
        }
        writer.write_all(b"]")
    }

    fn begin_array_value<W: ?Sized + std::io::Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> std::io::Result<()> {
        writer.write_all(if first { b"\n" } else { b",\n" })?;
        self.write_indent(writer)
    }

    fn end_array_value<W: ?Sized + std::io::Write>(
        &mut self,
        _writer: &mut W,
    ) -> std::io::Result<()> {
        self.has_value = true;
        Ok(())
    }

    fn begin_object<W: ?Sized + std::io::Write>(&mut self, writer: &mut W) -> std::io::Result<()> {
        self.depth += 1;
        self.has_value = false;
        writer.write_all(b"{")
    }

    fn end_object<W: ?Sized + std::io::Write>(&mut self, writer: &mut W) -> std::io::Result<()> {
        self.depth -= 1;
        if self.has_value {
            writer.write_all(b"\n")?;
            self.write_indent(writer)?;
        }
        writer.write_all(b"}")
    }

    fn begin_object_key<W: ?Sized + std::io::Write>(
        &mut self,
        writer: &mut W,
        first: bool,
    ) -> std::io::Result<()> {
        writer.write_all(if first { b"\n" } else { b",\n" })?;
        self.write_indent(writer)
    }

    fn begin_object_value<W: ?Sized + std::io::Write>(
        &mut self,
        writer: &mut W,
    ) -> std::io::Result<()> {
        writer.write_all(b" : ")
    }

    fn end_object_value<W: ?Sized + std::io::Write>(
        &mut self,
        _writer: &mut W,
    ) -> std::io::Result<()> {
        self.has_value = true;
        Ok(())
    }
}

fn sort_json_value(val: Value) -> Value {
    match val {
        Value::Object(map) => {
            let mut sorted: BTreeMap<String, Value> = BTreeMap::new();
            for (k, v) in map {
                sorted.insert(k, sort_json_value(v));
            }
            let out: Map<String, Value> = sorted.into_iter().collect();
            Value::Object(out)
        }
        Value::Array(arr) => Value::Array(arr.into_iter().map(sort_json_value).collect()),
        other => other,
    }
}

fn apply_catalog_fix(
    config: &Config,
    path: &Path,
    cat_rel: &str,
    mut data: Value,
    live_keys: &HashSet<String>,
) -> Result<FixStats, String> {
    let mut stats = FixStats {
        path: cat_rel.to_string(),
        ..Default::default()
    };

    if let Some(strings) = data.get_mut("strings").and_then(Value::as_object_mut) {
        // Snapshot %lld twins to avoid borrow conflicts
        let keys: Vec<String> = strings.keys().cloned().collect();
        let mut twin_updates: Vec<(String, String, Value)> = Vec::new();

        for k in &keys {
            if !k.contains("%@") {
                continue;
            }
            let lld_key = k.replace("%@", "%lld");
            let Some(twin_locs) = strings
                .get(&lld_key)
                .and_then(|v| v.get("localizations"))
                .and_then(Value::as_object)
            else {
                continue;
            };
            let entry_locs = strings
                .get(k)
                .and_then(|v| v.get("localizations"))
                .and_then(Value::as_object);

            for lang in &config.i18n.languages {
                let already_translated = entry_locs
                    .and_then(|m| m.get(lang))
                    .and_then(|l| l.get("stringUnit"))
                    .and_then(Value::as_object)
                    .is_some_and(|su| {
                        su.get("value")
                            .and_then(Value::as_str)
                            .is_some_and(|v| !v.is_empty())
                            && su.get("state").and_then(Value::as_str) == Some("translated")
                    });
                if already_translated {
                    continue;
                }
                if let Some(twin_loc) = twin_locs.get(lang) {
                    if let Some(converted) = extract_other_or_unit(twin_loc) {
                        let new_loc = serde_json::json!({
                            "stringUnit": {
                                "state": "translated",
                                "value": converted
                            }
                        });
                        twin_updates.push((k.clone(), lang.clone(), new_loc));
                    }
                }
            }
        }

        for (k, lang, new_loc) in twin_updates {
            if let Some(entry) = strings.get_mut(&k).and_then(Value::as_object_mut) {
                let locs = entry
                    .entry("localizations")
                    .or_insert_with(|| Value::Object(Map::new()));
                if let Some(locs_map) = locs.as_object_mut() {
                    locs_map.insert(lang, new_loc);
                    stats.synced_twins += 1;
                }
            }
        }

        for (k, v) in strings.iter_mut() {
            if let Some(obj) = v.as_object_mut() {
                if obj.remove("comment").is_some() {
                    stats.removed_comments += 1;
                }
                obj.remove("isCommentAutoGenerated");
                if obj.get("extractionState").and_then(Value::as_str) == Some("stale")
                    && (k.contains('%') || live_keys.contains(k.as_str()))
                {
                    obj.remove("extractionState");
                    stats.removed_stale += 1;
                }
            }
        }
    }

    // Preserve top-level Xcode order (sourceLanguage, strings, version) while sorting strings keys
    let mut out_map = Map::new();
    if let Some(obj) = data.as_object() {
        for (k, v) in obj {
            if k == "strings" {
                out_map.insert(k.clone(), sort_json_value(v.clone()));
            } else {
                out_map.insert(k.clone(), v.clone());
            }
        }
    }
    let sorted_data = Value::Object(out_map);

    let mut buf = Vec::new();
    {
        let mut ser = serde_json::Serializer::with_formatter(&mut buf, XcodeJsonFormatter::new());
        sorted_data
            .serialize(&mut ser)
            .map_err(|e| format!("failed to serialize {}: {}", cat_rel, e))?;
    }
    buf.push(b'\n');

    // Validate round-trip before overwriting
    serde_json::from_slice::<Value>(&buf)
        .map_err(|e| format!("refusing to write invalid JSON for {}: {}", cat_rel, e))?;

    fs::write(path, buf).map_err(|e| format!("failed to write {}: {}", cat_rel, e))?;
    Ok(stats)
}

fn collect_stale_candidates(
    catalogs: &[(PathBuf, String, Value)],
) -> (Vec<String>, HashMap<String, Vec<usize>>) {
    let mut keys = Vec::new();
    let mut lookup: HashMap<String, Vec<usize>> = HashMap::new();
    let mut seen = HashSet::new();

    for (_, _, data) in catalogs {
        if let Some(strings) = data.get("strings").and_then(Value::as_object) {
            for (k, v) in strings {
                if !k.contains('%')
                    && v.get("extractionState").and_then(Value::as_str) == Some("stale")
                    && seen.insert(k.clone())
                {
                    let idx = keys.len();
                    let escaped = escape_swift_literal(k);
                    lookup.entry(k.clone()).or_default().push(idx);
                    if escaped != *k {
                        lookup.entry(escaped).or_default().push(idx);
                    }
                    keys.push(k.clone());
                }
            }
        }
    }

    (keys, lookup)
}

pub fn fix_catalogs(
    root: &Path,
    config: &Config,
    source_files: &[&SwiftFile],
) -> Result<Vec<FixStats>, String> {
    let mut loaded_catalogs = Vec::new();
    for cat in &config.i18n.catalogs {
        let path = root.join(&cat.path);
        if !path.is_file() {
            continue;
        }
        let text =
            fs::read_to_string(&path).map_err(|e| format!("failed to read {}: {}", cat.path, e))?;
        let data: Value = serde_json::from_str(&text)
            .map_err(|e| format!("invalid JSON in {}: {}", cat.path, e))?;
        loaded_catalogs.push((path, cat.path.clone(), data));
    }

    let (candidate_keys, lookup) = collect_stale_candidates(&loaded_catalogs);
    let mut live_keys = HashSet::new();

    if !candidate_keys.is_empty() {
        let found: Vec<bool> = {
            let flags: Vec<AtomicBool> = (0..candidate_keys.len())
                .map(|_| AtomicBool::new(false))
                .collect();
            for file in source_files {
                for tok in &file.tokens {
                    if tok.kind == TokenKind::StringSegment {
                        if let Some(indices) = lookup.get(file.token_text(tok)) {
                            for &idx in indices {
                                flags[idx].store(true, Ordering::Relaxed);
                            }
                        }
                    }
                }
            }
            flags
                .into_iter()
                .map(|f| f.load(Ordering::Relaxed))
                .collect()
        };
        for (k, is_live) in candidate_keys.into_iter().zip(found) {
            if is_live {
                live_keys.insert(k);
            }
        }
    }

    let mut all_stats = Vec::new();
    for (path, cat_rel, data) in loaded_catalogs {
        all_stats.push(apply_catalog_fix(
            config, &path, &cat_rel, data, &live_keys,
        )?);
    }
    Ok(all_stats)
}

/// Streaming variant of [`fix_catalogs`] that scans Swift source files in parallel without
/// retaining all `SwiftFile`s in memory.
pub fn fix_catalogs_streaming(
    root: &Path,
    config: &Config,
    source_paths: &[PathBuf],
) -> Result<Vec<FixStats>, String> {
    let mut loaded_catalogs = Vec::new();
    for cat in &config.i18n.catalogs {
        let path = root.join(&cat.path);
        if !path.is_file() {
            continue;
        }
        let text =
            fs::read_to_string(&path).map_err(|e| format!("failed to read {}: {}", cat.path, e))?;
        let data: Value = serde_json::from_str(&text)
            .map_err(|e| format!("invalid JSON in {}: {}", cat.path, e))?;
        loaded_catalogs.push((path, cat.path.clone(), data));
    }

    let (candidate_keys, lookup) = collect_stale_candidates(&loaded_catalogs);
    let mut live_keys = HashSet::new();

    if !candidate_keys.is_empty() {
        let flags: Vec<AtomicBool> = (0..candidate_keys.len())
            .map(|_| AtomicBool::new(false))
            .collect();
        source_paths.par_iter().for_each(|path| {
            let Ok(content) = fs::read_to_string(path) else {
                return;
            };
            let tokens = lex_swift(&content);
            for tok in &tokens {
                if tok.kind == TokenKind::StringSegment {
                    if let Some(indices) = lookup.get(tok.text(&content)) {
                        for &idx in indices {
                            if !flags[idx].load(Ordering::Relaxed) {
                                flags[idx].store(true, Ordering::Relaxed);
                            }
                        }
                    }
                }
            }
        });
        for (k, flag) in candidate_keys.into_iter().zip(flags) {
            if flag.load(Ordering::Relaxed) {
                live_keys.insert(k);
            }
        }
    }

    let mut all_stats = Vec::new();
    for (path, cat_rel, data) in loaded_catalogs {
        all_stats.push(apply_catalog_fix(
            config, &path, &cat_rel, data, &live_keys,
        )?);
    }
    Ok(all_stats)
}
