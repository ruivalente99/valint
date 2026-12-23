use crate::diagnostic::{Category, Diagnostic, Severity};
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
            _ => None,
        }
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
    }
}
