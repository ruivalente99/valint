use crate::config::Config;
use crate::diagnostic::{Category, Diagnostic, Severity};
use crate::files::{compile_globs, file_matches_dir_or_glob};
use crate::lexer::{SwiftFile, TokenKind};
use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

pub fn check(config: &Config, files: &[&SwiftFile]) -> Vec<Diagnostic> {
    if !config.is_category_enabled(Category::Numbers) {
        return Vec::new();
    }
    let sev = config.severity_for("numbers/magic-number", Category::Numbers);
    if sev == Severity::Off {
        return Vec::new();
    }

    static CONST_DECL_RE: OnceLock<Regex> = OnceLock::new();
    static ENUM_CASE_RE: OnceLock<Regex> = OnceLock::new();
    static AVAIL_RE: OnceLock<Regex> = OnceLock::new();
    static DESIGN_CALL_RE: OnceLock<Regex> = OnceLock::new();

    let const_decl_re = CONST_DECL_RE.get_or_init(|| {
        Regex::new(r"^\s*(?:public |private |internal |fileprivate |static |nonisolated\(unsafe\) )*(?:let|var)\s+\w+\s*(?::\s*[\w.<>\[\]?]+\s*)?=\s*-?\d").unwrap()
    });
    let enum_case_re = ENUM_CASE_RE.get_or_init(|| Regex::new(r"^\s*case\s+").unwrap());
    let avail_re = AVAIL_RE.get_or_init(|| Regex::new(r"[@#]available\b|#Preview\b").unwrap());
    let design_call_re = DESIGN_CALL_RE.get_or_init(|| {
        Regex::new(r"\b(?:spacing|cornerRadius)\s*[:(]|\.(?:padding|opacity|cornerRadius)\(")
            .unwrap()
    });

    let cfg = &config.numbers;
    let paths = config.effective_numbers_paths();
    let globs = compile_globs(paths);
    let exclude_globs = compile_globs(&cfg.exclude_paths);
    let allowed: HashSet<&str> = cfg.allowed.iter().map(String::as_str).collect();

    let mut diags = Vec::new();

    for file in files {
        if !file_matches_dir_or_glob(&file.rel_path, paths, &globs) {
            continue;
        }
        if !cfg.exclude_paths.is_empty()
            && file_matches_dir_or_glob(&file.rel_path, &cfg.exclude_paths, &exclude_globs)
        {
            continue;
        }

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
            if tok.kind != TokenKind::Number {
                continue;
            }
            let normalized = tok.text.replace('_', "");
            if allowed.contains(normalized.as_str()) {
                continue;
            }
            // Check unary minus allowed form (e.g. `-1`)
            if pos > 0 && toks[sig[pos - 1]].text == "-" {
                let neg = format!("-{}", normalized);
                if allowed.contains(neg.as_str()) {
                    continue;
                }
            }
            if file
                .suppressions
                .is_suppressed(tok.line, "numbers/magic-number", Category::Numbers)
            {
                continue;
            }
            // Ignore array subscripts `[N]`
            if cfg.ignore_array_subscripts
                && pos > 0
                && pos + 1 < sig.len()
                && toks[sig[pos - 1]].text == "["
                && toks[sig[pos + 1]].text == "]"
            {
                continue;
            }

            let line_text = file
                .code_lines
                .get(tok.line.saturating_sub(1))
                .map(String::as_str)
                .unwrap_or("");

            if avail_re.is_match(line_text) {
                continue;
            }
            if cfg.ignore_constants && const_decl_re.is_match(line_text) {
                continue;
            }
            if cfg.ignore_enum_cases && enum_case_re.is_match(line_text) {
                continue;
            }
            if cfg.ignore_design_calls && design_call_re.is_match(line_text) {
                continue;
            }

            diags.push(Diagnostic::new(
                &file.path,
                tok.line,
                tok.col,
                "numbers/magic-number",
                Category::Numbers,
                sev,
                format!("magic number `{}` — extract a named constant", tok.text),
            ));
        }
    }

    diags
}
