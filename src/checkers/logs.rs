use crate::config::Config;
use crate::diagnostic::{Category, Diagnostic, Severity};
use crate::files::{compile_globs, file_matches_dir_or_glob};
use crate::lang::matches_expected_language;
use crate::lexer::{SwiftFile, Token, TokenKind};
use globset::GlobSet;
use regex::{RegexSet, RegexSetBuilder};

struct ParsedStringLiteral {
    start_line: usize,
    start_col: usize,
    start_tok_idx: usize,
    static_text: String,
    preview_start: usize,
    preview_end: usize,
    interps: Vec<(usize, usize)>,
}

/// Extracts all top-level string literals (normal, raw `#"..."#`, and multiline `"""..."""`)
/// directly from the token stream, preserving exact nested interpolation token ranges.
fn extract_top_level_strings(file: &SwiftFile) -> Vec<ParsedStringLiteral> {
    let toks = &file.tokens;
    let mut out = Vec::new();
    let mut i = 0;

    while i < toks.len() {
        if toks[i].kind != TokenKind::StringSegment {
            i += 1;
            continue;
        }

        let start_tok_idx = i;
        let start_line = toks[i].line;
        let start_col = toks[i].col;
        let preview_start = toks[i].start;
        let mut preview_end = toks[i].end;
        let mut static_text = String::from(file.token_text(&toks[i]));
        let mut interps = Vec::new();

        let mut j = i + 1;
        let mut depth = 0usize;
        let mut current_interp_start = 0usize;

        while j < toks.len() {
            let t = &toks[j];
            if depth == 0 {
                if t.kind == TokenKind::StringInterpStart {
                    depth = 1;
                    current_interp_start = j + 1;
                    j += 1;
                } else {
                    break;
                }
            } else {
                match t.kind {
                    TokenKind::StringInterpStart => {
                        depth += 1;
                        j += 1;
                    }
                    TokenKind::StringInterpEnd => {
                        depth -= 1;
                        if depth == 0 {
                            interps.push((current_interp_start, j));
                            preview_end = t.end;
                            j += 1;
                            if j < toks.len() && toks[j].kind == TokenKind::StringSegment {
                                static_text.push_str(file.token_text(&toks[j]));
                                preview_end = toks[j].end;
                                j += 1;
                            }
                        } else {
                            j += 1;
                        }
                    }
                    _ => {
                        j += 1;
                    }
                }
            }
        }

        out.push(ParsedStringLiteral {
            start_line,
            start_col,
            start_tok_idx,
            static_text,
            preview_start,
            preview_end,
            interps,
        });
        i = j;
    }

    out
}

/// Finds the enclosing logger call line if `lit` starts on a logger line or is an argument
/// inside parentheses opened on a logger line.
fn enclosing_logger_line(
    file: &SwiftFile,
    lit: &ParsedStringLiteral,
    logger_lines: &[bool],
) -> Option<usize> {
    let line_idx = lit.start_line.saturating_sub(1);
    if logger_lines.get(line_idx).copied().unwrap_or(false) {
        return Some(lit.start_line);
    }

    // Walk backward to find an enclosing `(` opened on a logger line (for multi-line logger calls)
    let toks = &file.tokens;
    let mut paren_depth = 0usize;
    let mut k = lit.start_tok_idx;
    while k > 0 {
        k -= 1;
        let t = &toks[k];
        if t.kind == TokenKind::Punct {
            match file.token_text(t) {
                ")" => paren_depth += 1,
                "(" => {
                    if paren_depth == 0 {
                        let open_idx = t.line.saturating_sub(1);
                        if logger_lines.get(open_idx).copied().unwrap_or(false) {
                            return Some(t.line);
                        }
                        return None;
                    }
                    paren_depth -= 1;
                }
                "{" | "}" | ";" => return None,
                _ => {}
            }
        }
    }
    None
}

/// Checks if a token slice contains `.private` (e.g. `privacy: .private` or `.private(mask: .hash)`).
fn tokens_contain_dot_private(file: &SwiftFile, toks: &[Token]) -> bool {
    let mut saw_dot = false;
    for t in toks {
        match t.kind {
            TokenKind::LineComment | TokenKind::BlockComment | TokenKind::Newline => continue,
            TokenKind::Punct if file.token_text(t) == "." => {
                saw_dot = true;
            }
            TokenKind::Ident if saw_dot && file.token_text(t) == "private" => {
                return true;
            }
            _ => {
                saw_dot = false;
            }
        }
    }
    false
}

/// Checks if code outside string literals on `line_no` contains `.private`
/// (e.g., custom logger `AppLog.app.info("...", privacy: .private)`).
fn call_line_has_outer_private(file: &SwiftFile, line_no: usize) -> bool {
    let mut interp_depth = 0usize;
    let mut saw_dot = false;
    for t in &file.tokens {
        match t.kind {
            TokenKind::StringInterpStart => {
                interp_depth += 1;
                saw_dot = false;
                continue;
            }
            TokenKind::StringInterpEnd => {
                interp_depth = interp_depth.saturating_sub(1);
                saw_dot = false;
                continue;
            }
            _ => {}
        }
        if t.line < line_no {
            continue;
        }
        if t.line > line_no {
            break;
        }
        if interp_depth > 0 {
            continue;
        }
        match t.kind {
            TokenKind::LineComment | TokenKind::BlockComment | TokenKind::Newline => continue,
            TokenKind::Punct if file.token_text(t) == "." => saw_dot = true,
            TokenKind::Ident if saw_dot && file.token_text(t) == "private" => return true,
            _ => saw_dot = false,
        }
    }
    false
}

pub struct LogsContext<'a> {
    config: &'a Config,
    paths: &'a [String],
    globs: GlobSet,
    logger_set: RegexSet,
    sensitive_lower: Vec<String>,
    sev_raw_print: Severity,
    sev_lang: Severity,
    sev_sensitive: Severity,
    sev_empty: Severity,
}

impl<'a> LogsContext<'a> {
    pub fn new(config: &'a Config) -> Option<Self> {
        if !config.is_category_enabled(Category::Logs) {
            return None;
        }
        let cfg = &config.logs;
        let paths = config.effective_logs_paths();
        let valid_patterns: Vec<&str> = cfg
            .logger_patterns
            .iter()
            .filter(|p| regex::Regex::new(p).is_ok())
            .map(String::as_str)
            .collect();
        let logger_set = RegexSetBuilder::new(valid_patterns)
            .multi_line(true)
            .build()
            .unwrap_or_else(|_| RegexSet::empty());

        Some(Self {
            config,
            paths,
            globs: compile_globs(paths),
            logger_set,
            sensitive_lower: cfg
                .sensitive_identifiers
                .iter()
                .map(|s| s.to_ascii_lowercase())
                .collect(),
            sev_raw_print: config.severity_for("logs/raw-print", Category::Logs),
            sev_lang: config.severity_for("logs/non-english", Category::Logs),
            sev_sensitive: config.severity_for("logs/sensitive-interpolation", Category::Logs),
            sev_empty: config.severity_for("logs/empty-message", Category::Logs),
        })
    }

    pub fn check_file(&self, file: &SwiftFile, diags: &mut Vec<Diagnostic>) {
        if !file_matches_dir_or_glob(&file.rel_path, self.paths, &self.globs) {
            return;
        }

        let cfg = &self.config.logs;

        // Token-accurate raw print / debugPrint / NSLog / dump check
        if cfg.forbid_raw_print && self.sev_raw_print != Severity::Off {
            let toks = &file.tokens;
            let sig = &file.sig_tokens;

            for (pos, &ti) in sig.iter().enumerate() {
                let tok = &toks[ti];
                if tok.kind != TokenKind::Ident {
                    continue;
                }
                let text = file.token_text(tok);
                if !matches!(text, "print" | "debugPrint" | "NSLog" | "dump") {
                    continue;
                }
                let prev_is_dot = pos > 0 && file.token_text(&toks[sig[pos - 1]]) == ".";
                let prev_is_func = pos > 0 && file.token_text(&toks[sig[pos - 1]]) == "func";
                let next_is_paren =
                    pos + 1 < sig.len() && file.token_text(&toks[sig[pos + 1]]) == "(";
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
                        self.sev_raw_print,
                        format!(
                            "avoid raw `{}(...)` in production code — use a structured logger",
                            text
                        ),
                    ));
                }
            }
        }

        let check_empty = cfg.forbid_empty_log && self.sev_empty != Severity::Off;
        let check_lang = cfg.log_language.is_some() && self.sev_lang != Severity::Off;
        let check_sensitive = cfg.require_privacy_for_sensitive
            && self.sev_sensitive != Severity::Off
            && !self.sensitive_lower.is_empty();

        if (!check_empty && !check_lang && !check_sensitive)
            || self.logger_set.is_empty()
            || !self.logger_set.is_match(&file.code)
        {
            return;
        }

        let line_count = file.line_count();
        let mut logger_lines = vec![false; line_count];
        for (idx, code_line) in file.code_lines_iter().enumerate() {
            if self.logger_set.is_match(code_line) {
                logger_lines[idx] = true;
            }
        }

        let strings = extract_top_level_strings(file);
        for lit in strings {
            let Some(call_line) = enclosing_logger_line(file, &lit, &logger_lines) else {
                continue;
            };

            let is_suppressed = |rule: &str, extra_line: usize| {
                file.suppressions
                    .is_suppressed(call_line, rule, Category::Logs)
                    || file
                        .suppressions
                        .is_suppressed(lit.start_line, rule, Category::Logs)
                    || file
                        .suppressions
                        .is_suppressed(extra_line, rule, Category::Logs)
            };

            // Empty log message (only when there are no interpolations)
            if check_empty
                && lit.interps.is_empty()
                && lit.static_text.is_empty()
                && !is_suppressed("logs/empty-message", lit.start_line)
            {
                diags.push(Diagnostic::new(
                    &file.path,
                    lit.start_line,
                    lit.start_col,
                    "logs/empty-message",
                    Category::Logs,
                    self.sev_empty,
                    "empty log message string literal",
                ));
            }

            // Log message language (checked against static text with interpolations stripped)
            if let Some(ref expected) = cfg.log_language {
                if check_lang
                    && !lit.static_text.trim().is_empty()
                    && !matches_expected_language(&lit.static_text, expected, false)
                    && !is_suppressed("logs/non-english", lit.start_line)
                {
                    let raw_slice = &file.content[lit.preview_start..lit.preview_end];
                    let preview: String = raw_slice
                        .chars()
                        .map(|c| if c == '\n' || c == '\r' { ' ' } else { c })
                        .take(80)
                        .collect();
                    diags.push(Diagnostic::new(
                        &file.path,
                        lit.start_line,
                        lit.start_col,
                        "logs/non-english",
                        Category::Logs,
                        self.sev_lang,
                        format!(
                            "logger/diagnostic message must be in `{}`: \"{}\"",
                            expected,
                            preview.trim()
                        ),
                    ));
                }
            }

            // Sensitive identifier interpolation without privacy: .private
            if check_sensitive && !lit.interps.is_empty() {
                let outer_private = call_line_has_outer_private(file, call_line);
                if !outer_private {
                    'interp_loop: for &(interp_start, interp_end) in &lit.interps {
                        let interp_toks = &file.tokens[interp_start..interp_end];
                        if tokens_contain_dot_private(file, interp_toks) {
                            continue;
                        }
                        for tok in interp_toks {
                            if tok.kind != TokenKind::Ident {
                                continue;
                            }
                            let ident_lower =
                                file.token_text(tok).trim_matches('`').to_ascii_lowercase();
                            if let Some(hit) = self.sensitive_lower.iter().find(|s| {
                                ident_lower == s.as_str() || ident_lower.contains(s.as_str())
                            }) {
                                if !is_suppressed("logs/sensitive-interpolation", tok.line) {
                                    diags.push(Diagnostic::new(
                                        &file.path,
                                        tok.line,
                                        tok.col,
                                        "logs/sensitive-interpolation",
                                        Category::Logs,
                                        self.sev_sensitive,
                                        format!(
                                            "potentially sensitive value (`{}`) interpolated in log without `privacy: .private`",
                                            hit
                                        ),
                                    ));
                                    break 'interp_loop;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

pub fn check(config: &Config, files: &[&SwiftFile]) -> Vec<Diagnostic> {
    let Some(ctx) = LogsContext::new(config) else {
        return Vec::new();
    };
    let mut diags = Vec::new();
    for file in files {
        ctx.check_file(file, &mut diags);
    }
    diags
}
