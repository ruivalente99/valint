use crate::config::Config;
use crate::diagnostic::{Category, Diagnostic, Severity};
use crate::files::{compile_globs, file_matches_dir_or_glob};
use crate::lang::matches_expected_language;
use crate::lexer::{SwiftFile, TokenKind};
use regex::Regex;
use std::sync::OnceLock;

fn strip_interpolations_inline(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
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
            i = j;
            continue;
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

pub fn check(config: &Config, files: &[&SwiftFile]) -> Vec<Diagnostic> {
    if !config.is_category_enabled(Category::Logs) {
        return Vec::new();
    }

    static LITERAL_RE: OnceLock<Regex> = OnceLock::new();
    static INTERP_RE: OnceLock<Regex> = OnceLock::new();
    let literal_re = LITERAL_RE.get_or_init(|| Regex::new(r#""((?:[^"\\\n]|\\.)*)""#).unwrap());
    let interp_re = INTERP_RE.get_or_init(|| Regex::new(r"\\\(([^)]*)\)").unwrap());

    let cfg = &config.logs;
    let paths = config.effective_logs_paths();
    let globs = compile_globs(paths);
    let logger_res: Vec<Regex> = cfg
        .logger_patterns
        .iter()
        .filter_map(|p| Regex::new(p).ok())
        .collect();
    let sensitive_lower: Vec<String> = cfg
        .sensitive_identifiers
        .iter()
        .map(|s| s.to_ascii_lowercase())
        .collect();

    let sev_raw_print = config.severity_for("logs/raw-print", Category::Logs);
    let sev_lang = config.severity_for("logs/non-english", Category::Logs);
    let sev_sensitive = config.severity_for("logs/sensitive-interpolation", Category::Logs);
    let sev_empty = config.severity_for("logs/empty-message", Category::Logs);

    let mut diags = Vec::new();

    for file in files {
        if !file_matches_dir_or_glob(&file.rel_path, paths, &globs) {
            continue;
        }

        // Token-accurate raw print / debugPrint / NSLog / dump check
        if cfg.forbid_raw_print && sev_raw_print != Severity::Off {
            let toks = &file.tokens;
            let sig: Vec<usize> = toks
                .iter()
                .enumerate()
                .filter(|(_, t)| {
                    !matches!(
                        t.kind,
                        TokenKind::LineComment | TokenKind::BlockComment | TokenKind::Newline
                    )
                })
                .map(|(i, _)| i)
                .collect();

            for (pos, &ti) in sig.iter().enumerate() {
                let tok = &toks[ti];
                if tok.kind != TokenKind::Ident {
                    continue;
                }
                if !matches!(tok.text.as_str(), "print" | "debugPrint" | "NSLog" | "dump") {
                    continue;
                }
                let prev_is_dot = pos > 0 && toks[sig[pos - 1]].text == ".";
                let prev_is_func = pos > 0 && toks[sig[pos - 1]].text == "func";
                let next_is_paren = pos + 1 < sig.len() && toks[sig[pos + 1]].text == "(";
                if !prev_is_dot
                    && !prev_is_func
                    && next_is_paren
                    && !file
                        .suppressions
                        .is_suppressed(tok.line, "logs/raw-print", Category::Logs)
                {
                    diags.push(Diagnostic::new(
                        &file.path,
                        tok.line,
                        tok.col,
                        "logs/raw-print",
                        Category::Logs,
                        sev_raw_print,
                        format!(
                            "avoid raw `{}(...)` in production code — use a structured logger",
                            tok.text
                        ),
                    ));
                }
            }
        }

        for (idx, code_line) in file.code_lines.iter().enumerate() {
            let line_no = idx + 1;
            if !logger_res.iter().any(|re| re.is_match(code_line)) {
                continue;
            }

            let has_private_marker =
                code_line.contains(".private") || code_line.contains("privacy: .private");

            for cap in literal_re.captures_iter(code_line) {
                let whole = cap.get(0).unwrap();
                let lit = &cap[1];

                // Empty log message
                if cfg.forbid_empty_log
                    && sev_empty != Severity::Off
                    && lit.is_empty()
                    && !file.suppressions.is_suppressed(
                        line_no,
                        "logs/empty-message",
                        Category::Logs,
                    )
                {
                    diags.push(Diagnostic::new(
                        &file.path,
                        line_no,
                        whole.start() + 1,
                        "logs/empty-message",
                        Category::Logs,
                        sev_empty,
                        "empty log message string literal",
                    ));
                }

                // Log message language
                if let Some(ref expected) = cfg.log_language {
                    if sev_lang != Severity::Off
                        && !file.suppressions.is_suppressed(
                            line_no,
                            "logs/non-english",
                            Category::Logs,
                        )
                    {
                        let cleaned = strip_interpolations_inline(lit);
                        if !cleaned.trim().is_empty()
                            && !matches_expected_language(&cleaned, expected, false)
                        {
                            let preview: String = lit.chars().take(80).collect();
                            diags.push(Diagnostic::new(
                                &file.path,
                                line_no,
                                whole.start() + 1,
                                "logs/non-english",
                                Category::Logs,
                                sev_lang,
                                format!(
                                    "logger/diagnostic message must be in `{}`: \"{}\"",
                                    expected, preview
                                ),
                            ));
                        }
                    }
                }

                // Sensitive identifier interpolation without privacy: .private
                if cfg.require_privacy_for_sensitive
                    && sev_sensitive != Severity::Off
                    && !has_private_marker
                    && !file.suppressions.is_suppressed(
                        line_no,
                        "logs/sensitive-interpolation",
                        Category::Logs,
                    )
                {
                    for icap in interp_re.captures_iter(lit) {
                        let expr = icap[1].to_ascii_lowercase();
                        if let Some(hit) = sensitive_lower.iter().find(|s| {
                            expr.split(|c: char| !c.is_alphanumeric() && c != '_')
                                .any(|word| word == s.as_str() || word.contains(s.as_str()))
                        }) {
                            diags.push(Diagnostic::new(
                                &file.path,
                                line_no,
                                whole.start() + 1,
                                "logs/sensitive-interpolation",
                                Category::Logs,
                                sev_sensitive,
                                format!(
                                    "potentially sensitive value (`{}`) interpolated in log without `privacy: .private`",
                                    hit
                                ),
                            ));
                            break;
                        }
                    }
                }
            }
        }
    }

    diags
}
