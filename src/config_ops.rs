//! Comment-preserving `.valintconfig` editing and smart configuration recommendations.
//!
//! This module powers `valint config` and is also available directly to Rust
//! library consumers (with zero CLI dependencies, so `--no-default-features`
//! stays minimal).

use crate::config::{detect_project, Config, ProjectDetection};
use crate::diagnostic::{Category, Severity, ALL_RULES};
use crate::files::{compile_globs, discover_swift_files};
use crate::{CheckOptions, ValintEngine};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::path::Path;
use toml_edit::{value as toml_value, Array, ArrayOfTables, DocumentMut, Item, Table, Value};

/// Value type of a known `.valintconfig` key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyKind {
    /// Boolean flag (`true` / `false`).
    Bool,
    /// Non-negative integer threshold.
    Usize,
    /// Optional non-negative integer threshold (`none` to unset).
    OptUsize,
    /// Plain string setting.
    String,
    /// Optional string setting (`none` to unset).
    OptString,
    /// List of strings (CSV or JSON array syntax).
    StringList,
    /// Optional two-float range `[min, max]` with `min <= max`.
    FloatPair,
}

/// Metadata for a configurable scalar or list key in `.valintconfig`.
#[derive(Debug, Clone, Copy)]
pub struct ConfigKeyMeta {
    /// Dotted key path (e.g. `"swift.max_file_lines"`).
    pub key: &'static str,
    /// Value type accepted by this key.
    pub kind: KeyKind,
    /// Short human-readable description.
    pub description: &'static str,
}

/// All supported scalar/list keys in `.valintconfig` (excluding dynamic `rules.*`).
pub const KNOWN_KEYS: &[ConfigKeyMeta] = &[
    // [project]
    ConfigKeyMeta {
        key: "project.sources",
        kind: KeyKind::StringList,
        description: "Source directories or globs to scan",
    },
    ConfigKeyMeta {
        key: "project.tests",
        kind: KeyKind::StringList,
        description: "Test directories or globs",
    },
    ConfigKeyMeta {
        key: "project.exclude",
        kind: KeyKind::StringList,
        description: "Glob patterns excluded from scanning",
    },
    ConfigKeyMeta {
        key: "project.ignore_aliases",
        kind: KeyKind::StringList,
        description: "Legacy inline ignore comment aliases",
    },
    ConfigKeyMeta {
        key: "project.forbidden_ignores",
        kind: KeyKind::StringList,
        description: "Inline ignore markers disallowed by strings/forbidden-ignore",
    },
    ConfigKeyMeta {
        key: "project.strict",
        kind: KeyKind::Bool,
        description: "Treat warnings as errors by default",
    },
    // [design]
    ConfigKeyMeta {
        key: "design.enabled",
        kind: KeyKind::Bool,
        description: "Enable design-token checks",
    },
    ConfigKeyMeta {
        key: "design.paths",
        kind: KeyKind::StringList,
        description: "Paths checked by design rules (defaults to project.sources)",
    },
    ConfigKeyMeta {
        key: "design.token_paths",
        kind: KeyKind::StringList,
        description: "Token definition paths exempt from raw color literal checks",
    },
    ConfigKeyMeta {
        key: "design.tint_only_paths",
        kind: KeyKind::StringList,
        description: "Paths checked only for tint band rules",
    },
    ConfigKeyMeta {
        key: "design.allowed_spacing",
        kind: KeyKind::StringList,
        description: "Raw numeric literals allowed in spacing:",
    },
    ConfigKeyMeta {
        key: "design.allowed_padding",
        kind: KeyKind::StringList,
        description: "Raw numeric literals allowed in .padding(...)",
    },
    ConfigKeyMeta {
        key: "design.allowed_radius",
        kind: KeyKind::StringList,
        description: "Raw numeric literals allowed in cornerRadius",
    },
    ConfigKeyMeta {
        key: "design.tint_band",
        kind: KeyKind::FloatPair,
        description: "Opacity range [min, max] flagged as magic tint",
    },
    ConfigKeyMeta {
        key: "design.tint_token_hint",
        kind: KeyKind::String,
        description: "Replacement hint for design/raw-tint",
    },
    ConfigKeyMeta {
        key: "design.spacing_token_hint",
        kind: KeyKind::String,
        description: "Replacement hint for design/raw-spacing",
    },
    ConfigKeyMeta {
        key: "design.radius_token_hint",
        kind: KeyKind::String,
        description: "Replacement hint for design/raw-radius",
    },
    ConfigKeyMeta {
        key: "design.system_colors_paths",
        kind: KeyKind::StringList,
        description: "Paths where system hierarchy colors are forbidden",
    },
    ConfigKeyMeta {
        key: "design.system_color_hint",
        kind: KeyKind::String,
        description: "Replacement hint for design/system-color",
    },
    ConfigKeyMeta {
        key: "design.prominent_requires_tint",
        kind: KeyKind::Bool,
        description: "Require nearby .tint(...) on prominent buttons",
    },
    ConfigKeyMeta {
        key: "design.prominent_tint_hint",
        kind: KeyKind::String,
        description: "Replacement hint for design/prominent-missing-tint",
    },
    ConfigKeyMeta {
        key: "design.prominent_window",
        kind: KeyKind::Usize,
        description: "Line window checked for .tint(...) after prominent styles",
    },
    ConfigKeyMeta {
        key: "design.forbid_raw_hex_colors",
        kind: KeyKind::Bool,
        description: "Flag raw Color(hex:)/Color(red:)/#colorLiteral outside token paths",
    },
    // [i18n]
    ConfigKeyMeta {
        key: "i18n.enabled",
        kind: KeyKind::Bool,
        description: "Enable .xcstrings localization catalog checks",
    },
    ConfigKeyMeta {
        key: "i18n.languages",
        kind: KeyKind::StringList,
        description: "Required localization language codes",
    },
    ConfigKeyMeta {
        key: "i18n.forbid_accents_in",
        kind: KeyKind::StringList,
        description: "Languages where accented characters trigger language-bleed",
    },
    ConfigKeyMeta {
        key: "i18n.allowlist",
        kind: KeyKind::StringList,
        description: "Values exempt from language-bleed checks",
    },
    ConfigKeyMeta {
        key: "i18n.check_placeholder_parity",
        kind: KeyKind::Bool,
        description: "Verify format specifiers match the source key",
    },
    // [strings]
    ConfigKeyMeta {
        key: "strings.enabled",
        kind: KeyKind::Bool,
        description: "Enable hardcoded string and comment hygiene checks",
    },
    ConfigKeyMeta {
        key: "strings.ui_paths",
        kind: KeyKind::StringList,
        description: "Paths checked for hardcoded UI strings",
    },
    ConfigKeyMeta {
        key: "strings.comment_paths",
        kind: KeyKind::StringList,
        description: "Paths checked for comment language and length",
    },
    ConfigKeyMeta {
        key: "strings.skip_ui_files",
        kind: KeyKind::StringList,
        description: "File names skipped by hardcoded UI string checks",
    },
    ConfigKeyMeta {
        key: "strings.extra_ui_calls",
        kind: KeyKind::StringList,
        description: "Additional UI APIs accepting user-facing strings",
    },
    ConfigKeyMeta {
        key: "strings.non_ui_line_patterns",
        kind: KeyKind::StringList,
        description: "Regex patterns marking lines as non-UI strings",
    },
    ConfigKeyMeta {
        key: "strings.comment_language",
        kind: KeyKind::OptString,
        description: "Required language for source comments (e.g. en)",
    },
    ConfigKeyMeta {
        key: "strings.max_comment_lines",
        kind: KeyKind::OptUsize,
        description: "Max consecutive comment lines per block",
    },
    // [logs]
    ConfigKeyMeta {
        key: "logs.enabled",
        kind: KeyKind::Bool,
        description: "Enable logging hygiene checks",
    },
    ConfigKeyMeta {
        key: "logs.paths",
        kind: KeyKind::StringList,
        description: "Paths checked by log rules (defaults to project.sources)",
    },
    ConfigKeyMeta {
        key: "logs.forbid_raw_print",
        kind: KeyKind::Bool,
        description: "Flag print/debugPrint/NSLog/dump in production code",
    },
    ConfigKeyMeta {
        key: "logs.logger_patterns",
        kind: KeyKind::StringList,
        description: "Regex patterns identifying logger calls",
    },
    ConfigKeyMeta {
        key: "logs.log_language",
        kind: KeyKind::OptString,
        description: "Required language for log messages (e.g. en)",
    },
    ConfigKeyMeta {
        key: "logs.require_privacy_for_sensitive",
        kind: KeyKind::Bool,
        description: "Require .private on sensitive interpolated identifiers",
    },
    ConfigKeyMeta {
        key: "logs.sensitive_identifiers",
        kind: KeyKind::StringList,
        description: "Identifier substrings treated as sensitive in logs",
    },
    ConfigKeyMeta {
        key: "logs.forbid_empty_log",
        kind: KeyKind::Bool,
        description: "Flag empty string literals passed to loggers",
    },
    // [swift]
    ConfigKeyMeta {
        key: "swift.enabled",
        kind: KeyKind::Bool,
        description: "Enable Swift & SwiftUI best-practice checks",
    },
    ConfigKeyMeta {
        key: "swift.paths",
        kind: KeyKind::StringList,
        description: "Paths checked by Swift rules (defaults to project.sources)",
    },
    ConfigKeyMeta {
        key: "swift.max_file_lines",
        kind: KeyKind::Usize,
        description: "Maximum lines per Swift file",
    },
    ConfigKeyMeta {
        key: "swift.max_function_lines",
        kind: KeyKind::Usize,
        description: "Maximum lines per function body",
    },
    ConfigKeyMeta {
        key: "swift.max_type_lines",
        kind: KeyKind::Usize,
        description: "Maximum lines per type declaration body",
    },
    ConfigKeyMeta {
        key: "swift.max_params",
        kind: KeyKind::Usize,
        description: "Maximum parameter count hint",
    },
    // [numbers]
    ConfigKeyMeta {
        key: "numbers.enabled",
        kind: KeyKind::Bool,
        description: "Enable magic-number checks",
    },
    ConfigKeyMeta {
        key: "numbers.paths",
        kind: KeyKind::StringList,
        description: "Paths checked by magic-number rules",
    },
    ConfigKeyMeta {
        key: "numbers.exclude_paths",
        kind: KeyKind::StringList,
        description: "Paths excluded from magic-number rules",
    },
    ConfigKeyMeta {
        key: "numbers.allowed",
        kind: KeyKind::StringList,
        description: "Numeric literals exempt from magic-number warnings",
    },
    ConfigKeyMeta {
        key: "numbers.ignore_constants",
        kind: KeyKind::Bool,
        description: "Ignore numeric literals in constant declarations",
    },
    ConfigKeyMeta {
        key: "numbers.ignore_enum_cases",
        kind: KeyKind::Bool,
        description: "Ignore numeric literals in enum raw values",
    },
    ConfigKeyMeta {
        key: "numbers.ignore_array_subscripts",
        kind: KeyKind::Bool,
        description: "Ignore numeric literals in subscripts",
    },
    ConfigKeyMeta {
        key: "numbers.ignore_design_calls",
        kind: KeyKind::Bool,
        description: "Ignore numeric literals in design modifier calls",
    },
    // [tests]
    ConfigKeyMeta {
        key: "tests.enabled",
        kind: KeyKind::Bool,
        description: "Enable test quality checks",
    },
    ConfigKeyMeta {
        key: "tests.paths",
        kind: KeyKind::StringList,
        description: "Paths checked by test rules (defaults to project.tests)",
    },
    ConfigKeyMeta {
        key: "tests.assertion_patterns",
        kind: KeyKind::StringList,
        description: "Extra regex patterns recognized as test assertions",
    },
    // [a11y]
    ConfigKeyMeta {
        key: "a11y.enabled",
        kind: KeyKind::Bool,
        description: "Enable accessibility checks",
    },
    ConfigKeyMeta {
        key: "a11y.paths",
        kind: KeyKind::StringList,
        description: "Paths checked by accessibility rules",
    },
    ConfigKeyMeta {
        key: "a11y.kit_paths",
        kind: KeyKind::StringList,
        description: "Shared UI kit paths (downgrades unlocalized a11y label to warning)",
    },
    ConfigKeyMeta {
        key: "a11y.chart_marks",
        kind: KeyKind::StringList,
        description: "Swift Charts mark constructors checked for accessibility labels",
    },
    // [spec]
    ConfigKeyMeta {
        key: "spec.enabled",
        kind: KeyKind::Bool,
        description: "Enable XcodeGen spec & bundle resource checks",
    },
    ConfigKeyMeta {
        key: "spec.spec_file",
        kind: KeyKind::OptString,
        description: "Path to XcodeGen project.yml",
    },
    ConfigKeyMeta {
        key: "spec.pbxproj_file",
        kind: KeyKind::OptString,
        description: "Path to .xcodeproj/project.pbxproj",
    },
    ConfigKeyMeta {
        key: "spec.parse_consumed_keys",
        kind: KeyKind::StringList,
        description: "XcodeGen keys consumed during parsing",
    },
    ConfigKeyMeta {
        key: "spec.allowed_resource_suffixes",
        kind: KeyKind::StringList,
        description: "Allowed file suffixes in PBXResourcesBuildPhase",
    },
];

/// Impact level of a [`Recommendation`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RecommendationImpact {
    /// Likely missing checks, broken paths, or security/logging gaps.
    High,
    /// Meaningful signal or strictness improvement.
    Medium,
    /// Optional cleanup or noise reduction.
    Low,
}

impl RecommendationImpact {
    /// Short uppercase badge for CLI display.
    pub fn cli_badge(self) -> &'static str {
        match self {
            RecommendationImpact::High => "HIGH",
            RecommendationImpact::Medium => "MED",
            RecommendationImpact::Low => "LOW",
        }
    }

    /// Lowercase string representation.
    pub fn as_str(self) -> &'static str {
        match self {
            RecommendationImpact::High => "high",
            RecommendationImpact::Medium => "medium",
            RecommendationImpact::Low => "low",
        }
    }
}

/// Atomic TOML configuration patch applied to `.valintconfig`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum ConfigPatch {
    /// Set a known dotted key to a parsed value.
    Set {
        /// Dotted key path (e.g. `"swift.max_file_lines"`).
        key: String,
        /// String-encoded value parsed according to the key's [`KeyKind`].
        value: String,
    },
    /// Remove a key from `.valintconfig`.
    Unset {
        /// Dotted key path.
        key: String,
    },
    /// Set a `[rules]` severity override for a rule ID or category name.
    SetRule {
        /// Rule ID (e.g. `"swift/any-view"`) or category name (e.g. `"numbers"`).
        target: String,
        /// Desired severity override.
        severity: Severity,
    },
    /// Remove a `[rules]` severity override.
    UnsetRule {
        /// Rule ID or category name.
        target: String,
    },
    /// Append an `[[i18n.catalogs]]` entry.
    AddCatalog {
        /// Relative path to the `.xcstrings` file.
        path: String,
        /// Whether to flag live keys marked `stale`.
        check_stale: bool,
    },
}

/// Actionable configuration recommendation computed for a project.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recommendation {
    /// Stable recommendation identifier (e.g. `"i18n/add-detected-catalogs"`).
    pub id: String,
    /// Relative impact/priority.
    pub impact: RecommendationImpact,
    /// Short summary title.
    pub title: String,
    /// Explanation of why this change is recommended.
    pub reason: String,
    /// Human-readable preview lines of the TOML changes.
    pub preview: Vec<String>,
    /// Patches applied when accepting this recommendation.
    pub patches: Vec<ConfigPatch>,
}

/// Looks up metadata for a dotted scalar/list configuration key.
pub fn find_key_meta(key: &str) -> Option<&'static ConfigKeyMeta> {
    let trimmed = key.trim();
    KNOWN_KEYS.iter().find(|k| k.key == trimmed)
}

/// Parses a boolean string (`true`/`1`/`yes`/`on` or `false`/`0`/`no`/`off`).
pub fn parse_bool(raw: &str) -> Result<bool, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "true" | "1" | "yes" | "on" => Ok(true),
        "false" | "0" | "no" | "off" => Ok(false),
        _ => Err(format!(
            "invalid boolean `{}` (expected true/false, yes/no, on/off, or 1/0)",
            raw
        )),
    }
}

/// Parses a severity string (`error`, `warn`, `warning`, `info`, `off`).
pub fn parse_severity(raw: &str) -> Result<Severity, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "error" | "err" => Ok(Severity::Error),
        "warning" | "warn" => Ok(Severity::Warning),
        "info" => Ok(Severity::Info),
        "off" => Ok(Severity::Off),
        _ => Err(format!(
            "invalid severity `{}` (valid: error, warn, info, off)",
            raw
        )),
    }
}

/// Parses a string list from either JSON array syntax (`["a", "b"]`) or CSV (`a, b`).
pub fn parse_string_list(raw: &str) -> Result<Vec<String>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "[]" {
        return Ok(Vec::new());
    }
    if trimmed.starts_with('[') {
        let items: Vec<String> = serde_json::from_str(trimmed)
            .map_err(|e| format!("invalid string list `{}`: {}", raw, e))?;
        return Ok(items
            .into_iter()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect());
    }
    Ok(trimmed
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect())
}

/// Parses a two-float range from `"min,max"` or `"[min, max]"` and checks `min <= max`.
pub fn parse_float_pair(raw: &str) -> Result<[f64; 2], String> {
    let inner = raw
        .trim()
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .unwrap_or(raw.trim());
    let parts: Vec<&str> = inner
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if parts.len() != 2 {
        return Err(format!(
            "invalid float pair `{}` (expected `min,max` or `[min, max]`)",
            raw
        ));
    }
    let min: f64 = parts[0]
        .parse()
        .map_err(|_| format!("invalid float `{}` in tint_band", parts[0]))?;
    let max: f64 = parts[1]
        .parse()
        .map_err(|_| format!("invalid float `{}` in tint_band", parts[1]))?;
    if !min.is_finite() || !max.is_finite() {
        return Err("tint_band values must be finite numbers".to_string());
    }
    if min > max {
        return Err(format!("tint_band min ({}) must be <= max ({})", min, max));
    }
    Ok([min, max])
}

/// Checks whether a `[rules]` target matches a known rule ID or category name.
pub fn is_valid_rule_target(target: &str) -> bool {
    ALL_RULES.iter().any(|r| r.id == target) || Category::ALL.iter().any(|c| c.as_str() == target)
}

fn format_string_list(items: &[String]) -> String {
    serde_json::to_string(items).unwrap_or_else(|_| "[]".to_string())
}

fn format_opt_string(v: &Option<String>) -> String {
    v.clone().unwrap_or_else(|| "none".to_string())
}

fn format_opt_usize(v: &Option<usize>) -> String {
    v.map(|n| n.to_string())
        .unwrap_or_else(|| "none".to_string())
}

fn format_opt_pair(v: &Option<[f64; 2]>) -> String {
    v.map(|[a, b]| format!("[{}, {}]", a, b))
        .unwrap_or_else(|| "none".to_string())
}

/// Reads the effective value of a dotted configuration key from `config`.
pub fn get_config_key(config: &Config, key: &str) -> Result<String, String> {
    let trimmed = key.trim();
    if let Some(target) = trimmed.strip_prefix("rules.") {
        if !is_valid_rule_target(target) {
            return Err(format!(
                "unknown rule or category `{}` (run `valint rules` to list valid targets)",
                target
            ));
        }
        return if let Some(&sev) = config.rules.get(target) {
            Ok(sev.as_str().to_string())
        } else if ALL_RULES.iter().any(|r| r.id == target) {
            let cat = ALL_RULES
                .iter()
                .find(|r| r.id == target)
                .map(|r| r.category)
                .unwrap_or(Category::Swift);
            Ok(config.severity_for(target, cat).as_str().to_string())
        } else {
            Ok("default".to_string())
        };
    }

    let val = match trimmed {
        // [project]
        "project.sources" => format_string_list(&config.project.sources),
        "project.tests" => format_string_list(&config.project.tests),
        "project.exclude" => format_string_list(&config.project.exclude),
        "project.ignore_aliases" => format_string_list(&config.project.ignore_aliases),
        "project.forbidden_ignores" => format_string_list(&config.project.forbidden_ignores),
        "project.strict" => config.project.strict.to_string(),
        // [design]
        "design.enabled" => config.design.enabled.to_string(),
        "design.paths" => format_string_list(&config.design.paths),
        "design.token_paths" => format_string_list(&config.design.token_paths),
        "design.tint_only_paths" => format_string_list(&config.design.tint_only_paths),
        "design.allowed_spacing" => format_string_list(&config.design.allowed_spacing),
        "design.allowed_padding" => format_string_list(&config.design.allowed_padding),
        "design.allowed_radius" => format_string_list(&config.design.allowed_radius),
        "design.tint_band" => format_opt_pair(&config.design.tint_band),
        "design.tint_token_hint" => config.design.tint_token_hint.clone(),
        "design.spacing_token_hint" => config.design.spacing_token_hint.clone(),
        "design.radius_token_hint" => config.design.radius_token_hint.clone(),
        "design.system_colors_paths" => format_string_list(&config.design.system_colors_paths),
        "design.system_color_hint" => config.design.system_color_hint.clone(),
        "design.prominent_requires_tint" => config.design.prominent_requires_tint.to_string(),
        "design.prominent_tint_hint" => config.design.prominent_tint_hint.clone(),
        "design.prominent_window" => config.design.prominent_window.to_string(),
        "design.forbid_raw_hex_colors" => config.design.forbid_raw_hex_colors.to_string(),
        // [i18n]
        "i18n.enabled" => config.i18n.enabled.to_string(),
        "i18n.languages" => format_string_list(&config.i18n.languages),
        "i18n.forbid_accents_in" => format_string_list(&config.i18n.forbid_accents_in),
        "i18n.allowlist" => format_string_list(&config.i18n.allowlist),
        "i18n.check_placeholder_parity" => config.i18n.check_placeholder_parity.to_string(),
        // [strings]
        "strings.enabled" => config.strings.enabled.to_string(),
        "strings.ui_paths" => format_string_list(&config.strings.ui_paths),
        "strings.comment_paths" => format_string_list(&config.strings.comment_paths),
        "strings.skip_ui_files" => format_string_list(&config.strings.skip_ui_files),
        "strings.extra_ui_calls" => format_string_list(&config.strings.extra_ui_calls),
        "strings.non_ui_line_patterns" => format_string_list(&config.strings.non_ui_line_patterns),
        "strings.comment_language" => format_opt_string(&config.strings.comment_language),
        "strings.max_comment_lines" => format_opt_usize(&config.strings.max_comment_lines),
        // [logs]
        "logs.enabled" => config.logs.enabled.to_string(),
        "logs.paths" => format_string_list(&config.logs.paths),
        "logs.forbid_raw_print" => config.logs.forbid_raw_print.to_string(),
        "logs.logger_patterns" => format_string_list(&config.logs.logger_patterns),
        "logs.log_language" => format_opt_string(&config.logs.log_language),
        "logs.require_privacy_for_sensitive" => {
            config.logs.require_privacy_for_sensitive.to_string()
        }
        "logs.sensitive_identifiers" => format_string_list(&config.logs.sensitive_identifiers),
        "logs.forbid_empty_log" => config.logs.forbid_empty_log.to_string(),
        // [swift]
        "swift.enabled" => config.swift.enabled.to_string(),
        "swift.paths" => format_string_list(&config.swift.paths),
        "swift.max_file_lines" => config.swift.max_file_lines.to_string(),
        "swift.max_function_lines" => config.swift.max_function_lines.to_string(),
        "swift.max_type_lines" => config.swift.max_type_lines.to_string(),
        "swift.max_params" => config.swift.max_params.to_string(),
        // [numbers]
        "numbers.enabled" => config.numbers.enabled.to_string(),
        "numbers.paths" => format_string_list(&config.numbers.paths),
        "numbers.exclude_paths" => format_string_list(&config.numbers.exclude_paths),
        "numbers.allowed" => format_string_list(&config.numbers.allowed),
        "numbers.ignore_constants" => config.numbers.ignore_constants.to_string(),
        "numbers.ignore_enum_cases" => config.numbers.ignore_enum_cases.to_string(),
        "numbers.ignore_array_subscripts" => config.numbers.ignore_array_subscripts.to_string(),
        "numbers.ignore_design_calls" => config.numbers.ignore_design_calls.to_string(),
        // [tests]
        "tests.enabled" => config.tests.enabled.to_string(),
        "tests.paths" => format_string_list(&config.tests.paths),
        "tests.assertion_patterns" => format_string_list(&config.tests.assertion_patterns),
        // [a11y]
        "a11y.enabled" => config.a11y.enabled.to_string(),
        "a11y.paths" => format_string_list(&config.a11y.paths),
        "a11y.kit_paths" => format_string_list(&config.a11y.kit_paths),
        "a11y.chart_marks" => format_string_list(&config.a11y.chart_marks),
        // [spec]
        "spec.enabled" => config.spec.enabled.to_string(),
        "spec.spec_file" => format_opt_string(&config.spec.spec_file),
        "spec.pbxproj_file" => format_opt_string(&config.spec.pbxproj_file),
        "spec.parse_consumed_keys" => format_string_list(&config.spec.parse_consumed_keys),
        "spec.allowed_resource_suffixes" => {
            format_string_list(&config.spec.allowed_resource_suffixes)
        }
        _ => return Err(format!("unknown config key `{}`", trimmed)),
    };
    Ok(val)
}

fn ensure_table<'a>(doc: &'a mut DocumentMut, section: &str) -> &'a mut Table {
    if !doc.contains_key(section) || doc[section].is_none() {
        doc[section] = Item::Table(Table::new());
    }
    doc[section]
        .as_table_mut()
        .expect("section should be a TOML table")
}

fn make_string_array(items: &[String]) -> Array {
    let mut arr = Array::new();
    for item in items {
        arr.push(item.as_str());
    }
    arr
}

fn is_unset_sentinel(raw: &str) -> bool {
    matches!(
        raw.trim().to_ascii_lowercase().as_str(),
        "" | "none" | "null"
    )
}

fn set_table_value(table: &mut Table, field: &str, new_val: Value) {
    if let Some(existing) = table.get_mut(field) {
        if let Some(old_val) = existing.as_value() {
            let mut val = new_val;
            *val.decor_mut() = old_val.decor().clone();
            *existing = Item::Value(val);
            return;
        }
        *existing = Item::Value(new_val);
    } else {
        table.insert(field, Item::Value(new_val));
    }
}

fn set_table_item_value(table: &mut Table, field: &str, raw_val: Value) {
    set_table_value(table, field, raw_val);
}

fn apply_set_key(doc: &mut DocumentMut, key: &str, raw_value: &str) -> Result<(), String> {
    let trimmed = key.trim();
    if let Some(target) = trimmed.strip_prefix("rules.") {
        if matches!(raw_value.trim().to_ascii_lowercase().as_str(), "reset") {
            return apply_unset_rule(doc, target);
        }
        let sev = parse_severity(raw_value)?;
        return apply_set_rule(doc, target, sev);
    }

    let meta = find_key_meta(trimmed).ok_or_else(|| format!("unknown config key `{}`", trimmed))?;
    let (section, field) = trimmed
        .split_once('.')
        .ok_or_else(|| format!("invalid config key `{}`", trimmed))?;

    match meta.kind {
        KeyKind::Bool => {
            let b = parse_bool(raw_value)?;
            let table = ensure_table(doc, section);
            set_table_value(table, field, Value::from(b));
        }
        KeyKind::Usize => {
            let n: usize = raw_value
                .trim()
                .parse()
                .map_err(|_| format!("invalid integer `{}` for `{}`", raw_value, trimmed))?;
            let n_i64 = i64::try_from(n)
                .map_err(|_| format!("integer `{}` out of range for `{}`", raw_value, trimmed))?;
            let table = ensure_table(doc, section);
            set_table_value(table, field, Value::from(n_i64));
        }
        KeyKind::OptUsize => {
            if is_unset_sentinel(raw_value) {
                if let Some(table) = doc.get_mut(section).and_then(Item::as_table_mut) {
                    table.remove(field);
                }
            } else {
                let n: usize = raw_value
                    .trim()
                    .parse()
                    .map_err(|_| format!("invalid integer `{}` for `{}`", raw_value, trimmed))?;
                let n_i64 = i64::try_from(n).map_err(|_| {
                    format!("integer `{}` out of range for `{}`", raw_value, trimmed)
                })?;
                let table = ensure_table(doc, section);
                set_table_value(table, field, Value::from(n_i64));
            }
        }
        KeyKind::String => {
            let table = ensure_table(doc, section);
            set_table_value(table, field, Value::from(raw_value.trim()));
        }
        KeyKind::OptString => {
            if is_unset_sentinel(raw_value) {
                if let Some(table) = doc.get_mut(section).and_then(Item::as_table_mut) {
                    table.remove(field);
                }
            } else {
                let table = ensure_table(doc, section);
                set_table_value(table, field, Value::from(raw_value.trim()));
            }
        }
        KeyKind::StringList => {
            let items = parse_string_list(raw_value)?;
            let table = ensure_table(doc, section);
            set_table_item_value(table, field, Value::Array(make_string_array(&items)));
        }
        KeyKind::FloatPair => {
            if is_unset_sentinel(raw_value) {
                if let Some(table) = doc.get_mut(section).and_then(Item::as_table_mut) {
                    table.remove(field);
                }
            } else {
                let [min, max] = parse_float_pair(raw_value)?;
                let mut arr = Array::new();
                arr.push(min);
                arr.push(max);
                let table = ensure_table(doc, section);
                set_table_item_value(table, field, Value::Array(arr));
            }
        }
    }
    Ok(())
}

fn apply_unset_key(doc: &mut DocumentMut, key: &str) -> Result<(), String> {
    let trimmed = key.trim();
    if let Some(target) = trimmed.strip_prefix("rules.") {
        return apply_unset_rule(doc, target);
    }
    if find_key_meta(trimmed).is_none() {
        return Err(format!("unknown config key `{}`", trimmed));
    }
    let (section, field) = trimmed
        .split_once('.')
        .ok_or_else(|| format!("invalid config key `{}`", trimmed))?;
    if let Some(table) = doc.get_mut(section).and_then(Item::as_table_mut) {
        table.remove(field);
    }
    Ok(())
}

fn apply_set_rule(doc: &mut DocumentMut, target: &str, severity: Severity) -> Result<(), String> {
    let trimmed = target.trim();
    if !is_valid_rule_target(trimmed) {
        return Err(format!(
            "unknown rule or category `{}` (run `valint rules` to list valid targets)",
            trimmed
        ));
    }
    let table = ensure_table(doc, "rules");
    set_table_value(table, trimmed, Value::from(severity.as_str()));
    Ok(())
}

fn apply_unset_rule(doc: &mut DocumentMut, target: &str) -> Result<(), String> {
    let trimmed = target.trim();
    if !is_valid_rule_target(trimmed) {
        return Err(format!(
            "unknown rule or category `{}` (run `valint rules` to list valid targets)",
            trimmed
        ));
    }
    if let Some(table) = doc.get_mut("rules").and_then(Item::as_table_mut) {
        table.remove(trimmed);
    }
    Ok(())
}

/// Appends an `[[i18n.catalogs]]` entry to `doc` if not already present.
pub fn add_catalog_entry(doc: &mut DocumentMut, path: &str, check_stale: bool) {
    let i18n_table = ensure_table(doc, "i18n");
    if let Some(existing) = i18n_table
        .get("catalogs")
        .and_then(Item::as_array_of_tables)
    {
        if existing
            .iter()
            .any(|t| t.get("path").and_then(Item::as_str) == Some(path))
        {
            return;
        }
    }
    let mut entry = Table::new();
    entry.insert("path", toml_value(path));
    entry.insert("check_stale", toml_value(check_stale));

    if !i18n_table.contains_key("catalogs") {
        i18n_table.insert("catalogs", Item::ArrayOfTables(ArrayOfTables::new()));
    }
    if let Some(arr) = i18n_table
        .get_mut("catalogs")
        .and_then(Item::as_array_of_tables_mut)
    {
        arr.push(entry);
    }
}

fn parse_doc(toml_text: &str) -> Result<DocumentMut, String> {
    toml_text
        .parse::<DocumentMut>()
        .map_err(|e| format!("invalid TOML: {}", e))
}

fn finalize_doc(doc: DocumentMut) -> Result<String, String> {
    let mut out = doc.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    toml::from_str::<Config>(&out)
        .map_err(|e| format!("resulting config failed validation: {}", e))?;
    Ok(out)
}

/// Updates a single key in `.valintconfig` while preserving comments and formatting.
pub fn set_config_key(toml_text: &str, key: &str, raw_value: &str) -> Result<String, String> {
    let mut doc = parse_doc(toml_text)?;
    apply_set_key(&mut doc, key, raw_value)?;
    finalize_doc(doc)
}

/// Removes a single key (or `[rules]` override) from `.valintconfig`.
pub fn unset_config_key(toml_text: &str, key: &str) -> Result<String, String> {
    let mut doc = parse_doc(toml_text)?;
    apply_unset_key(&mut doc, key)?;
    finalize_doc(doc)
}

/// Sets or resets (`None`) a rule or category override under `[rules]`.
pub fn set_rule_severity(
    toml_text: &str,
    target: &str,
    severity: Option<Severity>,
) -> Result<String, String> {
    let mut doc = parse_doc(toml_text)?;
    match severity {
        Some(sev) => apply_set_rule(&mut doc, target, sev)?,
        None => apply_unset_rule(&mut doc, target)?,
    }
    finalize_doc(doc)
}

/// Enables or disables a lint category. Enabling also clears any `[rules].<cat> = "off"` override.
pub fn set_category_enabled(
    toml_text: &str,
    category: Category,
    enabled: bool,
) -> Result<String, String> {
    let mut doc = parse_doc(toml_text)?;
    let section = category.as_str();
    let table = ensure_table(&mut doc, section);
    set_table_value(table, "enabled", Value::from(enabled));
    if enabled {
        if let Some(rules) = doc.get_mut("rules").and_then(Item::as_table_mut) {
            if rules.get(section).and_then(Item::as_str) == Some("off") {
                rules.remove(section);
            }
        }
    }
    finalize_doc(doc)
}

/// Applies a batch of [`ConfigPatch`] operations to `.valintconfig` preserving comments.
pub fn apply_config_patches(toml_text: &str, patches: &[ConfigPatch]) -> Result<String, String> {
    let mut doc = parse_doc(toml_text)?;
    for patch in patches {
        match patch {
            ConfigPatch::Set { key, value } => apply_set_key(&mut doc, key, value)?,
            ConfigPatch::Unset { key } => apply_unset_key(&mut doc, key)?,
            ConfigPatch::SetRule { target, severity } => {
                apply_set_rule(&mut doc, target, *severity)?
            }
            ConfigPatch::UnsetRule { target } => apply_unset_rule(&mut doc, target)?,
            ConfigPatch::AddCatalog { path, check_stale } => {
                add_catalog_entry(&mut doc, path, *check_stale)
            }
        }
    }
    finalize_doc(doc)
}

/// Applies all patches from the given [`Recommendation`] list to `.valintconfig`.
///
/// Prune patches run before add-detected-sources patches so both can be
/// applied together in a single pass without clobbering newly added paths.
pub fn apply_recommendations(
    toml_text: &str,
    recommendations: &[Recommendation],
) -> Result<String, String> {
    let mut ordered: Vec<&Recommendation> = recommendations.iter().collect();
    ordered.sort_by_key(|r| {
        if r.id == "project/prune-missing-paths" {
            0
        } else if r.id == "project/add-detected-sources" {
            2
        } else {
            1
        }
    });
    let patches: Vec<ConfigPatch> = ordered
        .into_iter()
        .flat_map(|r| r.patches.iter().cloned())
        .collect();
    apply_config_patches(toml_text, &patches)
}

fn scan_swift_imports(root: &Path, config: &Config) -> (usize, bool, bool) {
    let mut dirs: Vec<String> = Vec::new();
    for src in &config.project.sources {
        if !dirs.contains(src) {
            dirs.push(src.clone());
        }
    }
    let exclude = compile_globs(&config.project.exclude);
    let files = discover_swift_files(root, &dirs, &exclude);
    let mut has_swiftui = false;
    let mut has_charts = false;
    for rel in &files {
        if let Ok(content) = fs::read_to_string(root.join(rel)) {
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed == "import SwiftUI" || trimmed.starts_with("import SwiftUI ") {
                    has_swiftui = true;
                } else if trimmed == "import Charts" || trimmed.starts_with("import Charts ") {
                    has_charts = true;
                }
            }
        }
        if has_swiftui && has_charts {
            break;
        }
    }
    (files.len(), has_swiftui, has_charts)
}

fn source_already_covered(existing: &[String], candidate: &str) -> bool {
    existing.iter().any(|item| {
        item == candidate
            || candidate.starts_with(&format!("{}/", item.trim_end_matches('/')))
            || item.trim_end_matches('/') == "."
    })
}

fn effective_langs_after_sync(config: &Config, detection: &ProjectDetection) -> BTreeSet<String> {
    let mut langs: BTreeSet<String> = config.i18n.languages.iter().cloned().collect();
    if !detection.catalogs.is_empty() {
        for l in &detection.detected_languages {
            langs.insert(l.clone());
        }
    }
    langs
}

/// Analyzes `root` and `config` to produce prioritized, deterministic configuration recommendations.
pub fn recommend_config(root: &Path, config: &Config) -> Vec<Recommendation> {
    let detection = detect_project(root);
    let mut recs: Vec<Recommendation> = Vec::new();

    // 1. Prune missing source/test paths
    let missing_sources: Vec<String> = config
        .project
        .sources
        .iter()
        .filter(|s| s.as_str() != "." && !root.join(s).exists())
        .cloned()
        .collect();
    let missing_tests: Vec<String> = config
        .project
        .tests
        .iter()
        .filter(|t| !root.join(t).exists())
        .cloned()
        .collect();
    if !missing_sources.is_empty() || !missing_tests.is_empty() {
        let mut patches = Vec::new();
        let mut preview = Vec::new();
        if !missing_sources.is_empty() {
            let kept: Vec<String> = config
                .project
                .sources
                .iter()
                .filter(|s| !missing_sources.contains(s))
                .cloned()
                .collect();
            let final_kept = if kept.is_empty() {
                detection.sources.clone()
            } else {
                kept
            };
            preview.push(format!(
                "project.sources = {}",
                format_string_list(&final_kept)
            ));
            patches.push(ConfigPatch::Set {
                key: "project.sources".to_string(),
                value: format_string_list(&final_kept),
            });
        }
        if !missing_tests.is_empty() {
            let kept: Vec<String> = config
                .project
                .tests
                .iter()
                .filter(|t| !missing_tests.contains(t))
                .cloned()
                .collect();
            preview.push(format!("project.tests = {}", format_string_list(&kept)));
            patches.push(ConfigPatch::Set {
                key: "project.tests".to_string(),
                value: format_string_list(&kept),
            });
        }
        recs.push(Recommendation {
            id: "project/prune-missing-paths".to_string(),
            impact: RecommendationImpact::High,
            title: "Remove missing source or test paths".to_string(),
            reason: format!(
                "Configured paths do not exist on disk: {}",
                missing_sources
                    .iter()
                    .chain(missing_tests.iter())
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            preview,
            patches,
        });
    }

    // 2. Add detected source dirs when project.sources != ["."]
    if config.project.sources != [".".to_string()] {
        let missing_detected_sources: Vec<String> = detection
            .sources
            .iter()
            .filter(|s| s.as_str() != "." && !source_already_covered(&config.project.sources, s))
            .cloned()
            .collect();
        if !missing_detected_sources.is_empty() {
            let mut merged: Vec<String> = config
                .project
                .sources
                .iter()
                .filter(|s| s.as_str() == "." || root.join(s).exists())
                .cloned()
                .collect();
            for s in &missing_detected_sources {
                if !merged.contains(s) {
                    merged.push(s.clone());
                }
            }
            recs.push(Recommendation {
                id: "project/add-detected-sources".to_string(),
                impact: RecommendationImpact::High,
                title: "Add detected Swift source directories".to_string(),
                reason: format!(
                    "Found source directories not covered by project.sources: {}",
                    missing_detected_sources.join(", ")
                ),
                preview: vec![format!("project.sources = {}", format_string_list(&merged))],
                patches: vec![ConfigPatch::Set {
                    key: "project.sources".to_string(),
                    value: format_string_list(&merged),
                }],
            });
        }
    }

    // 3. Add detected test dirs
    if config.tests.paths.is_empty() {
        let missing_detected_tests: Vec<String> = detection
            .tests
            .iter()
            .filter(|t| !source_already_covered(&config.project.tests, t))
            .cloned()
            .collect();
        if !missing_detected_tests.is_empty() {
            let mut merged: Vec<String> = config
                .project
                .tests
                .iter()
                .filter(|t| root.join(t).exists())
                .cloned()
                .collect();
            for t in &missing_detected_tests {
                if !merged.contains(t) {
                    merged.push(t.clone());
                }
            }
            let mut preview = vec![format!("project.tests = {}", format_string_list(&merged))];
            let mut patches = vec![ConfigPatch::Set {
                key: "project.tests".to_string(),
                value: format_string_list(&merged),
            }];
            if !config.tests.enabled {
                preview.push("tests.enabled = true".to_string());
                patches.push(ConfigPatch::Set {
                    key: "tests.enabled".to_string(),
                    value: "true".to_string(),
                });
            }
            recs.push(Recommendation {
                id: "project/add-detected-tests".to_string(),
                impact: RecommendationImpact::Medium,
                title: "Add detected test directories".to_string(),
                reason: format!(
                    "Found test directories not configured in project.tests: {}",
                    missing_detected_tests.join(", ")
                ),
                preview,
                patches,
            });
        }
    }

    // 4. Add unconfigured .xcstrings catalogs
    let configured_catalogs: HashSet<&str> = config
        .i18n
        .catalogs
        .iter()
        .map(|c| c.path.as_str())
        .collect();
    let new_catalogs: Vec<String> = detection
        .catalogs
        .iter()
        .filter(|c| !configured_catalogs.contains(c.as_str()))
        .cloned()
        .collect();
    if !new_catalogs.is_empty() {
        let mut preview = Vec::new();
        let mut patches = Vec::new();
        if !config.i18n.enabled {
            preview.push("i18n.enabled = true".to_string());
            patches.push(ConfigPatch::Set {
                key: "i18n.enabled".to_string(),
                value: "true".to_string(),
            });
        }
        for path in &new_catalogs {
            let check_stale = path.contains("Localizable");
            preview.push(format!(
                "[[i18n.catalogs]] path = \"{}\" (check_stale = {})",
                path, check_stale
            ));
            patches.push(ConfigPatch::AddCatalog {
                path: path.clone(),
                check_stale,
            });
        }
        recs.push(Recommendation {
            id: "i18n/add-detected-catalogs".to_string(),
            impact: RecommendationImpact::High,
            title: "Track discovered .xcstrings catalogs".to_string(),
            reason: format!(
                "Found {} unconfigured localization catalog(s) on disk.",
                new_catalogs.len()
            ),
            preview,
            patches,
        });
    }

    // 5. Sync languages from detected .xcstrings catalogs
    if !detection.catalogs.is_empty() {
        let current_langs: BTreeSet<&str> =
            config.i18n.languages.iter().map(String::as_str).collect();
        let missing_langs: Vec<String> = detection
            .detected_languages
            .iter()
            .filter(|l| !current_langs.contains(l.as_str()))
            .cloned()
            .collect();
        if !missing_langs.is_empty() {
            let merged_langs: Vec<String> = effective_langs_after_sync(config, &detection)
                .into_iter()
                .collect();
            let mut preview = vec![format!(
                "i18n.languages = {}",
                format_string_list(&merged_langs)
            )];
            let mut patches = vec![ConfigPatch::Set {
                key: "i18n.languages".to_string(),
                value: format_string_list(&merged_langs),
            }];
            if merged_langs.len() > 1
                && merged_langs.iter().any(|l| l.eq_ignore_ascii_case("en"))
                && !config
                    .i18n
                    .forbid_accents_in
                    .iter()
                    .any(|l| l.eq_ignore_ascii_case("en"))
            {
                let mut forbid = config.i18n.forbid_accents_in.clone();
                forbid.push("en".to_string());
                preview.push(format!(
                    "i18n.forbid_accents_in = {}",
                    format_string_list(&forbid)
                ));
                patches.push(ConfigPatch::Set {
                    key: "i18n.forbid_accents_in".to_string(),
                    value: format_string_list(&forbid),
                });
            }
            recs.push(Recommendation {
                id: "i18n/sync-catalog-languages".to_string(),
                impact: RecommendationImpact::High,
                title: "Sync i18n languages with .xcstrings catalogs".to_string(),
                reason: format!(
                    "Catalogs contain languages missing from i18n.languages: {}",
                    missing_langs.join(", ")
                ),
                preview,
                patches,
            });
        }
    }

    // 6. Disable unused i18n category
    if config.i18n.enabled && config.i18n.catalogs.is_empty() && detection.catalogs.is_empty() {
        recs.push(Recommendation {
            id: "i18n/disable-unused".to_string(),
            impact: RecommendationImpact::Low,
            title: "Disable unused i18n category".to_string(),
            reason: "No .xcstrings localization catalogs are configured or detected.".to_string(),
            preview: vec!["i18n.enabled = false".to_string()],
            patches: vec![ConfigPatch::Set {
                key: "i18n.enabled".to_string(),
                value: "false".to_string(),
            }],
        });
    }

    // 7. Wire detected XcodeGen / pbxproj files
    let missing_spec_file = detection
        .spec_file
        .as_ref()
        .filter(|_| config.spec.spec_file.is_none());
    let missing_pbxproj = detection
        .pbxproj_file
        .as_ref()
        .filter(|_| config.spec.pbxproj_file.is_none());
    if missing_spec_file.is_some() || missing_pbxproj.is_some() {
        let mut preview = Vec::new();
        let mut patches = Vec::new();
        if !config.spec.enabled {
            preview.push("spec.enabled = true".to_string());
            patches.push(ConfigPatch::Set {
                key: "spec.enabled".to_string(),
                value: "true".to_string(),
            });
        }
        if let Some(spec) = missing_spec_file {
            preview.push(format!("spec.spec_file = \"{}\"", spec));
            patches.push(ConfigPatch::Set {
                key: "spec.spec_file".to_string(),
                value: spec.clone(),
            });
        }
        if let Some(pbx) = missing_pbxproj {
            preview.push(format!("spec.pbxproj_file = \"{}\"", pbx));
            patches.push(ConfigPatch::Set {
                key: "spec.pbxproj_file".to_string(),
                value: pbx.clone(),
            });
        }
        recs.push(Recommendation {
            id: "spec/wire-project-files".to_string(),
            impact: RecommendationImpact::High,
            title: "Wire detected XcodeGen / Xcode project files".to_string(),
            reason: "Detected project spec or .pbxproj files not yet linked in [spec].".to_string(),
            preview,
            patches,
        });
    }

    // 8. Disable unused spec category
    if config.spec.enabled
        && config.spec.spec_file.is_none()
        && config.spec.pbxproj_file.is_none()
        && detection.spec_file.is_none()
        && detection.pbxproj_file.is_none()
    {
        recs.push(Recommendation {
            id: "spec/disable-unused".to_string(),
            impact: RecommendationImpact::Low,
            title: "Disable unused XcodeGen spec category".to_string(),
            reason: "No project.yml or .xcodeproj/project.pbxproj was configured or detected."
                .to_string(),
            preview: vec!["spec.enabled = false".to_string()],
            patches: vec![ConfigPatch::Set {
                key: "spec.enabled".to_string(),
                value: "false".to_string(),
            }],
        });
    }

    let (swift_file_count, has_swiftui, _has_charts) = scan_swift_imports(root, config);

    // 9. Enable UI categories when SwiftUI is imported
    if has_swiftui && (!config.design.enabled || !config.a11y.enabled) {
        let mut preview = Vec::new();
        let mut patches = Vec::new();
        if !config.design.enabled {
            preview.push("design.enabled = true".to_string());
            patches.push(ConfigPatch::Set {
                key: "design.enabled".to_string(),
                value: "true".to_string(),
            });
        }
        if !config.a11y.enabled {
            preview.push("a11y.enabled = true".to_string());
            patches.push(ConfigPatch::Set {
                key: "a11y.enabled".to_string(),
                value: "true".to_string(),
            });
        }
        recs.push(Recommendation {
            id: "swiftui/enable-ui-categories".to_string(),
            impact: RecommendationImpact::Medium,
            title: "Enable design and accessibility checks for SwiftUI".to_string(),
            reason: "SwiftUI imports were found in your sources, but design or a11y is disabled."
                .to_string(),
            preview,
            patches,
        });
    }

    // 10. Disable UI categories in pure Swift packages
    if swift_file_count > 0
        && !has_swiftui
        && detection.has_package_swift
        && (config.design.enabled || config.a11y.enabled)
    {
        let mut preview = Vec::new();
        let mut patches = Vec::new();
        if config.design.enabled {
            preview.push("design.enabled = false".to_string());
            patches.push(ConfigPatch::Set {
                key: "design.enabled".to_string(),
                value: "false".to_string(),
            });
        }
        if config.a11y.enabled {
            preview.push("a11y.enabled = false".to_string());
            patches.push(ConfigPatch::Set {
                key: "a11y.enabled".to_string(),
                value: "false".to_string(),
            });
        }
        recs.push(Recommendation {
            id: "package/disable-ui-categories".to_string(),
            impact: RecommendationImpact::Low,
            title: "Disable UI categories in non-SwiftUI package".to_string(),
            reason: "Package.swift exists and no SwiftUI imports were found in source files."
                .to_string(),
            preview,
            patches,
        });
    }

    // 11. Elevate swift/any-view to error for SwiftUI projects
    if has_swiftui
        && config.swift.enabled
        && !config.rules.contains_key("swift/any-view")
        && config.severity_for("swift/any-view", Category::Swift) == Severity::Warning
    {
        recs.push(Recommendation {
            id: "swift/elevate-any-view".to_string(),
            impact: RecommendationImpact::Medium,
            title: "Promote swift/any-view to error".to_string(),
            reason: "AnyView hurts SwiftUI diffing performance; enforce it as an error."
                .to_string(),
            preview: vec!["rules.\"swift/any-view\" = \"error\"".to_string()],
            patches: vec![ConfigPatch::SetRule {
                target: "swift/any-view".to_string(),
                severity: Severity::Error,
            }],
        });
    }

    // 12. Harden production logging
    if config.logs.enabled
        && (!config.logs.forbid_raw_print || !config.logs.require_privacy_for_sensitive)
    {
        let mut preview = Vec::new();
        let mut patches = Vec::new();
        if !config.logs.forbid_raw_print {
            preview.push("logs.forbid_raw_print = true".to_string());
            patches.push(ConfigPatch::Set {
                key: "logs.forbid_raw_print".to_string(),
                value: "true".to_string(),
            });
        }
        if !config.logs.require_privacy_for_sensitive {
            preview.push("logs.require_privacy_for_sensitive = true".to_string());
            patches.push(ConfigPatch::Set {
                key: "logs.require_privacy_for_sensitive".to_string(),
                value: "true".to_string(),
            });
        }
        recs.push(Recommendation {
            id: "logs/harden-production-logging".to_string(),
            impact: RecommendationImpact::High,
            title: "Harden production logging rules".to_string(),
            reason: "Prevent raw print statements and unredacted sensitive values in logs."
                .to_string(),
            preview,
            patches,
        });
    }

    // 13. Enforce consistent English comments/logs in multilingual projects
    let all_langs = effective_langs_after_sync(config, &detection);
    if all_langs.len() > 1
        && all_langs.iter().any(|l| l.eq_ignore_ascii_case("en"))
        && config.strings.comment_language.is_none()
        && config.logs.log_language.is_none()
    {
        recs.push(Recommendation {
            id: "strings/enforce-english-code-copy".to_string(),
            impact: RecommendationImpact::Low,
            title: "Enforce English comments and log messages".to_string(),
            reason: "Multilingual project includes English — keep code comments and logs consistently in English."
                .to_string(),
            preview: vec![
                "strings.comment_language = \"en\"".to_string(),
                "logs.log_language = \"en\"".to_string(),
            ],
            patches: vec![
                ConfigPatch::Set {
                    key: "strings.comment_language".to_string(),
                    value: "en".to_string(),
                },
                ConfigPatch::Set {
                    key: "logs.log_language".to_string(),
                    value: "en".to_string(),
                },
            ],
        });
    }

    // 14. Enable strict mode when the codebase is currently clean
    if !config.project.strict && swift_file_count > 0 {
        let engine = ValintEngine::from_config(root.to_path_buf(), config.clone());
        let report = engine.check(&CheckOptions::default());
        if report.files_scanned > 0 && report.error_count() == 0 && report.warning_count() == 0 {
            recs.push(Recommendation {
                id: "project/enable-strict-mode".to_string(),
                impact: RecommendationImpact::Medium,
                title: "Enable strict mode (warnings as errors)".to_string(),
                reason: format!(
                    "All {} scanned Swift file(s) currently have 0 errors and 0 warnings.",
                    report.files_scanned
                ),
                preview: vec!["project.strict = true".to_string()],
                patches: vec![ConfigPatch::Set {
                    key: "project.strict".to_string(),
                    value: "true".to_string(),
                }],
            });
        }
    }

    recs.sort_by(|a, b| a.impact.cmp(&b.impact).then_with(|| a.id.cmp(&b.id)));
    recs
}
