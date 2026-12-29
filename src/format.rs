use crate::diagnostic::{Category, Diagnostic, Severity, ALL_RULES};
use serde::Serialize;
use std::collections::BTreeMap;
use std::io::IsTerminal;
use std::path::Path;
use std::time::Duration;

/// Output encoding supported by [`format_diagnostics`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OutputFormat {
    /// Human-readable terminal lines with optional ANSI colors.
    #[default]
    Cli,
    /// Xcode issue navigator format (`path:line: level: [valint] rule: message`).
    Xcode,
    /// Pretty-printed JSON report object including counts and diagnostics.
    Json,
    /// GitHub Actions workflow command annotations.
    Github,
    /// Aggregate counts grouped by category and rule ID.
    Summary,
    /// Static Analysis Results Interchange Format (SARIF 2.1.0) JSON.
    Sarif,
}

impl OutputFormat {
    /// Parses a format name or alias (case-insensitive).
    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "cli" | "text" | "pretty" => Some(OutputFormat::Cli),
            "xcode" => Some(OutputFormat::Xcode),
            "json" => Some(OutputFormat::Json),
            "github" | "gha" => Some(OutputFormat::Github),
            "summary" | "stats" => Some(OutputFormat::Summary),
            "sarif" => Some(OutputFormat::Sarif),
            _ => None,
        }
    }
}

#[derive(Debug, Serialize)]
struct SarifLog<'a> {
    #[serde(rename = "$schema")]
    schema: &'static str,
    version: &'static str,
    runs: [SarifRun<'a>; 1],
}

#[derive(Debug, Serialize)]
struct SarifRun<'a> {
    tool: SarifTool,
    results: Vec<SarifResult<'a>>,
}

#[derive(Debug, Serialize)]
struct SarifTool {
    driver: SarifDriver,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifDriver {
    name: &'static str,
    version: &'static str,
    information_uri: &'static str,
    rules: Vec<SarifRule>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifRule {
    id: &'static str,
    short_description: SarifMessage<'static>,
    default_configuration: SarifRuleConfig,
    properties: SarifRuleProperties,
}

#[derive(Debug, Serialize)]
struct SarifRuleConfig {
    level: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    enabled: Option<bool>,
}

#[derive(Debug, Serialize)]
struct SarifRuleProperties {
    category: &'static str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifResult<'a> {
    rule_id: &'a str,
    level: &'static str,
    message: SarifMessage<'a>,
    locations: [SarifLocation; 1],
    #[serde(skip_serializing_if = "Option::is_none")]
    properties: Option<SarifResultProperties<'a>>,
}

#[derive(Debug, Serialize)]
struct SarifResultProperties<'a> {
    hint: &'a str,
}

#[derive(Debug, Serialize)]
struct SarifMessage<'a> {
    text: &'a str,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifLocation {
    physical_location: SarifPhysicalLocation,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifPhysicalLocation {
    artifact_location: SarifArtifactLocation,
    region: SarifRegion,
}

#[derive(Debug, Serialize)]
struct SarifArtifactLocation {
    uri: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SarifRegion {
    start_line: usize,
    start_column: usize,
}

fn sarif_level(severity: Severity) -> &'static str {
    match severity {
        Severity::Error => "error",
        Severity::Warning => "warning",
        Severity::Info => "note",
        Severity::Off => "none",
    }
}

#[derive(Debug, Serialize)]
struct JsonReport<'a> {
    files_scanned: usize,
    elapsed_ms: u128,
    errors: usize,
    warnings: usize,
    info: usize,
    diagnostics: &'a [Diagnostic],
}

fn use_color() -> bool {
    std::env::var_os("NO_COLOR").is_none() && std::io::stdout().is_terminal()
}

fn display_path(path: &Path, root: &Path) -> String {
    path.strip_prefix(root)
        .unwrap_or(path)
        .to_string_lossy()
        .replace('\\', "/")
}

/// Formats a slice of diagnostics using the selected [`OutputFormat`].
///
/// Relative paths in [`OutputFormat::Cli`] and [`OutputFormat::Github`] are
/// stripped against `root` and normalized to forward slashes.
pub fn format_diagnostics(
    diagnostics: &[Diagnostic],
    format: OutputFormat,
    root: &Path,
    files_scanned: usize,
    elapsed: Duration,
) -> String {
    let errors = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .count();
    let warnings = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Warning)
        .count();
    let info = diagnostics
        .iter()
        .filter(|d| d.severity == Severity::Info)
        .count();

    match format {
        OutputFormat::Cli => {
            let color = use_color();
            let mut out = String::new();
            for d in diagnostics {
                let tag = match (color, d.severity) {
                    (true, Severity::Error) => "\x1b[1;31mFAIL\x1b[0m",
                    (true, Severity::Warning) => "\x1b[1;33mWARN\x1b[0m",
                    (true, Severity::Info) => "\x1b[1;36mINFO\x1b[0m",
                    _ => d.severity.cli_tag(),
                };
                let p = display_path(&d.path, root);
                if color {
                    out.push_str(&format!(
                        "{} {}:{}:{} \x1b[2m[{}]\x1b[0m {}\n",
                        tag, p, d.line, d.col, d.rule, d.message
                    ));
                } else {
                    out.push_str(&format!(
                        "{} {}:{}:{} [{}] {}\n",
                        tag, p, d.line, d.col, d.rule, d.message
                    ));
                }
                if let Some(hint) = &d.hint {
                    if !hint.trim().is_empty() {
                        if color {
                            out.push_str(&format!(
                                "  \x1b[2;36mhint:\x1b[0m \x1b[2m{}\x1b[0m\n",
                                hint
                            ));
                        } else {
                            out.push_str(&format!("  hint: {}\n", hint));
                        }
                    }
                }
            }
            out.push_str(&format!(
                "valint: {} errors, {} warnings, {} info ({} files in {}ms)\n",
                errors,
                warnings,
                info,
                files_scanned,
                elapsed.as_millis()
            ));
            out
        }
        OutputFormat::Xcode => {
            let mut out = String::new();
            for d in diagnostics {
                let level = match d.severity {
                    Severity::Error => "error",
                    Severity::Warning => "warning",
                    Severity::Info => "note",
                    Severity::Off => continue,
                };
                out.push_str(&format!(
                    "{}:{}: {}: [valint] {}: {}\n",
                    d.path.display(),
                    d.line,
                    level,
                    d.rule,
                    d.message
                ));
            }
            out
        }
        OutputFormat::Json => {
            let report = JsonReport {
                files_scanned,
                elapsed_ms: elapsed.as_millis(),
                errors,
                warnings,
                info,
                diagnostics,
            };
            serde_json::to_string_pretty(&report).unwrap_or_else(|_| "{}".to_string()) + "\n"
        }
        OutputFormat::Github => {
            let mut out = String::new();
            for d in diagnostics {
                let level = match d.severity {
                    Severity::Error => "error",
                    Severity::Warning => "warning",
                    Severity::Info => "notice",
                    Severity::Off => continue,
                };
                let p = display_path(&d.path, root);
                out.push_str(&format!(
                    "::{} file={},line={},col={},title={}::{}\n",
                    level, p, d.line, d.col, d.rule, d.message
                ));
            }
            out
        }
        OutputFormat::Summary => {
            let mut by_cat: BTreeMap<Category, (usize, usize, usize)> = BTreeMap::new();
            let mut by_rule: BTreeMap<&str, (Severity, usize)> = BTreeMap::new();
            for d in diagnostics {
                let entry = by_cat.entry(d.category).or_default();
                match d.severity {
                    Severity::Error => entry.0 += 1,
                    Severity::Warning => entry.1 += 1,
                    Severity::Info => entry.2 += 1,
                    Severity::Off => {}
                }
                let r = by_rule.entry(d.rule.as_str()).or_insert((d.severity, 0));
                r.1 += 1;
            }
            let mut out = String::new();
            out.push_str(&format!(
                "valint summary: {} errors, {} warnings, {} info ({} files in {}ms)\n",
                errors,
                warnings,
                info,
                files_scanned,
                elapsed.as_millis()
            ));
            if !by_cat.is_empty() {
                out.push_str("\nBy category:\n");
                for (cat, (e, w, i)) in &by_cat {
                    out.push_str(&format!(
                        "  {:<10} {:>4} errors  {:>4} warnings  {:>4} info\n",
                        cat.as_str(),
                        e,
                        w,
                        i
                    ));
                }
                out.push_str("\nBy rule:\n");
                for (rule, (sev, count)) in &by_rule {
                    out.push_str(&format!("  {:<38} {:<7} {}\n", rule, sev.as_str(), count));
                }
            }
            out
        }
        OutputFormat::Sarif => {
            let rules: Vec<SarifRule> = ALL_RULES
                .iter()
                .map(|r| SarifRule {
                    id: r.id,
                    short_description: SarifMessage {
                        text: r.description,
                    },
                    default_configuration: SarifRuleConfig {
                        level: sarif_level(r.default_severity),
                        enabled: (r.default_severity == Severity::Off).then_some(false),
                    },
                    properties: SarifRuleProperties {
                        category: r.category.as_str(),
                    },
                })
                .collect();

            let results: Vec<SarifResult<'_>> = diagnostics
                .iter()
                .filter(|d| d.severity != Severity::Off)
                .map(|d| SarifResult {
                    rule_id: &d.rule,
                    level: sarif_level(d.severity),
                    message: SarifMessage { text: &d.message },
                    locations: [SarifLocation {
                        physical_location: SarifPhysicalLocation {
                            artifact_location: SarifArtifactLocation {
                                uri: display_path(&d.path, root),
                            },
                            region: SarifRegion {
                                start_line: d.line.max(1),
                                start_column: d.col.max(1),
                            },
                        },
                    }],
                    properties: d
                        .hint
                        .as_deref()
                        .filter(|h| !h.trim().is_empty())
                        .map(|hint| SarifResultProperties { hint }),
                })
                .collect();

            let log = SarifLog {
                schema: "https://json.schemastore.org/sarif-2.1.0.json",
                version: "2.1.0",
                runs: [SarifRun {
                    tool: SarifTool {
                        driver: SarifDriver {
                            name: "valint",
                            version: env!("CARGO_PKG_VERSION"),
                            information_uri: "https://github.com/ruivalente99/valint",
                            rules,
                        },
                    },
                    results,
                }],
            };
            serde_json::to_string_pretty(&log).unwrap_or_else(|_| "{}".to_string()) + "\n"
        }
    }
}
