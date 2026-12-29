use crate::config::Config;
use crate::diagnostic::{Category, Diagnostic, Severity};
use crate::files::{compile_globs, file_matches_dir_or_glob};
use crate::lexer::{SwiftFile, TokenKind};
use globset::GlobSet;
use regex::Regex;
use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::OnceLock;

struct NumbersRegexes {
    const_decl: Regex,
    enum_case: Regex,
    avail: Regex,
    design_call: Regex,
}

fn numbers_regexes() -> &'static NumbersRegexes {
    static RE: OnceLock<NumbersRegexes> = OnceLock::new();
    RE.get_or_init(|| NumbersRegexes {
        const_decl: Regex::new(
            r"^\s*(?:public |private |internal |fileprivate |static |nonisolated\(unsafe\) )*(?:let|var)\s+\w+\s*(?::\s*[\w.<>\[\]?]+\s*)?=\s*-?\d",
        )
        .unwrap(),
        enum_case: Regex::new(r"^\s*case\s+").unwrap(),
        avail: Regex::new(r"[@#]available\b|#Preview\b").unwrap(),
        design_call: Regex::new(
            r"\b(?:spacing|cornerRadius)\s*[:(]|\.(?:padding|opacity|cornerRadius)\(",
        )
        .unwrap(),
    })
}

pub struct NumbersContext<'a> {
    config: &'a Config,
    paths: &'a [String],
    globs: GlobSet,
    exclude_globs: GlobSet,
    allowed: HashSet<&'a str>,
    sev: Severity,
}

impl<'a> NumbersContext<'a> {
    pub fn new(config: &'a Config) -> Option<Self> {
        if !config.is_category_enabled(Category::Numbers) {
            return None;
        }
        let sev = config.severity_for("numbers/magic-number", Category::Numbers);
        if sev == Severity::Off {
            return None;
        }
        let cfg = &config.numbers;
        let paths = config.effective_numbers_paths();
        Some(Self {
            config,
            paths,
            globs: compile_globs(paths),
            exclude_globs: compile_globs(&cfg.exclude_paths),
            allowed: cfg.allowed.iter().map(String::as_str).collect(),
            sev,
        })
    }

    pub fn check_file(&self, file: &SwiftFile, diags: &mut Vec<Diagnostic>) {
        let cfg = &self.config.numbers;
        if !file_matches_dir_or_glob(&file.rel_path, self.paths, &self.globs) {
            return;
        }
        if !cfg.exclude_paths.is_empty()
            && file_matches_dir_or_glob(&file.rel_path, &cfg.exclude_paths, &self.exclude_globs)
        {
            return;
        }

        let regexes = numbers_regexes();
        let toks = &file.tokens;
        let sig = &file.sig_tokens;
        let src = &file.content;

        for (pos, &ti) in sig.iter().enumerate() {
            let tok = &toks[ti];
            if tok.kind != TokenKind::Number {
                continue;
            }
            let tok_text = tok.text(src);
            let normalized: Cow<'_, str> = if tok_text.contains('_') {
                Cow::Owned(tok_text.replace('_', ""))
            } else {
                Cow::Borrowed(tok_text)
            };
            if self.allowed.contains(normalized.as_ref()) {
                continue;
            }
            // Check unary minus allowed form (e.g. `-1`)
            if pos > 0 && toks[sig[pos - 1]].text(src) == "-" {
                let neg = format!("-{}", normalized);
                if self.allowed.contains(neg.as_str()) {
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
                && toks[sig[pos - 1]].text(src) == "["
                && toks[sig[pos + 1]].text(src) == "]"
            {
                continue;
            }

            let line_text = file.code_line(tok.line.saturating_sub(1));

            if (line_text.contains("available") || line_text.contains("#Preview"))
                && regexes.avail.is_match(line_text)
            {
                continue;
            }
            if cfg.ignore_constants
                && (line_text.contains("let ") || line_text.contains("var "))
                && regexes.const_decl.is_match(line_text)
            {
                continue;
            }
            if cfg.ignore_enum_cases
                && line_text.contains("case ")
                && regexes.enum_case.is_match(line_text)
            {
                continue;
            }
            if cfg.ignore_design_calls
                && (line_text.contains("spacing")
                    || line_text.contains("cornerRadius")
                    || line_text.contains(".padding(")
                    || line_text.contains(".opacity("))
                && regexes.design_call.is_match(line_text)
            {
                continue;
            }

            diags.push(Diagnostic::new(
                &file.path,
                tok.line,
                tok.col,
                "numbers/magic-number",
                Category::Numbers,
                self.sev,
                format!("magic number `{}` — extract a named constant", tok_text),
            ));
        }
    }
}

pub fn check(config: &Config, files: &[&SwiftFile]) -> Vec<Diagnostic> {
    let Some(ctx) = NumbersContext::new(config) else {
        return Vec::new();
    };
    let mut diags = Vec::new();
    for file in files {
        ctx.check_file(file, &mut diags);
    }
    diags
}
