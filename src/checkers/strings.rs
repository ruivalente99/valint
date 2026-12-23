use crate::checkers::i18n::{normalize_format, SLOT};
use crate::config::Config;
use crate::diagnostic::{Category, Diagnostic, Severity};
use crate::files::{compile_globs, file_matches_dir_or_glob};
use crate::lang::matches_expected_language;
use crate::lexer::{SwiftFile, TokenKind};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

const DEFAULT_UI_CALLS: &[&str] = &[
    "Text",
    "Button",
    "Label",
    "Section",
    "Picker",
    "Toggle",
    "TextField",
    "SecureField",
    "Menu",
    "LabeledContent",
    "DisclosureGroup",
    "ContentUnavailableView",
    "ProgressView",
    "ShareLink",
    "Link",
    "ControlWidgetButton",
    "ControlWidgetToggle",
    "Gauge",
    "Tab",
    "TypeDisplayRepresentation",
    "DisplayRepresentation",
    "LocalizedStringKey",
    "LocalizedStringResource",
];

const DEFAULT_UI_MODIFIERS: &[&str] = &[
    "navigationTitle",
    "navigationSubtitle",
    "alert",
    "confirmationDialog",
    "accessibilityLabel",
    "accessibilityHint",
    "accessibilityValue",
    "help",
    "displayName",
    "description",
    "configurationDisplayName",
    "searchable",
    "badge",
    "value",
];

const LOCALIZING_IDENTS: &[&str] = &[
    "Text",
    "ExpandableText",
    "Button",
    "Label",
    "Section",
    "Toggle",
    "TonePill",
    "EmptyStateView",
];

const LOCALIZING_MODIFIERS: &[&str] = &[
    "navigationTitle",
    "accessibilityLabel",
    "accessibilityHint",
    "help",
];

fn unescape_swift(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('0') => out.push('\0'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

fn strip_interpolations(value: &str) -> String {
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

fn is_copy(value: &str) -> bool {
    static NOT_COPY_RE: OnceLock<Regex> = OnceLock::new();
    let not_copy_re = NOT_COPY_RE.get_or_init(|| {
        Regex::new(
            r"(?s)^(?:[\W\d_]*|#[0-9A-Fa-f]{3,8}|[a-z0-9]+(?:[._\-/][a-z0-9]+)+|[a-z][A-Za-z0-9]*|[A-Z0-9]+|[A-Z][a-z0-9]+(?:[A-Z][a-z0-9]+)+|%[@a-z]|(?:SELECT|INSERT|UPDATE|DELETE|CREATE|PRAGMA|ALTER)\b.*)$",
        )
        .unwrap()
    });

    if value.contains("\\(") || value.trim().is_empty() {
        return false;
    }
    if crate::lang::has_portuguese_accents(value) {
        return true;
    }
    if not_copy_re.is_match(value) {
        return false;
    }
    value.chars().next().is_some_and(|c| c.is_ascii_uppercase()) || value.contains(' ')
}

fn is_static_verbatim_ok(value: &str) -> bool {
    static OK_RE: OnceLock<Regex> = OnceLock::new();
    OK_RE
        .get_or_init(|| {
            Regex::new(
                r"^(?:[\W\d_\s•–—·→←«»()%/:,.\-+]+|\d{1,4}[/\-]\d{1,2}[/\-]\d{1,4}|\d[\d ,.]+\d)$",
            )
            .unwrap()
        })
        .is_match(value)
}

fn build_ui_call_regex(extra: &[String]) -> Regex {
    let mut funcs: Vec<String> = DEFAULT_UI_CALLS.iter().map(|s| regex::escape(s)).collect();
    let mut mods: Vec<String> = DEFAULT_UI_MODIFIERS
        .iter()
        .map(|s| regex::escape(s))
        .collect();
    for item in extra {
        if item.contains('.') {
            funcs.push(regex::escape(item));
        } else {
            funcs.push(regex::escape(item));
            mods.push(regex::escape(item));
        }
    }
    let pattern = format!(
        r"(?:\b(?:{})\s*\(|\bString\(\s*localized:|\.(?:{})\s*\()",
        funcs.join("|"),
        mods.join("|")
    );
    Regex::new(&pattern).unwrap()
}

fn build_localizing_ident_regex(extra: &[String]) -> Regex {
    let mut idents: Vec<String> = LOCALIZING_IDENTS.iter().map(|s| regex::escape(s)).collect();
    for item in extra {
        if !item.contains('.') && item.chars().next().is_some_and(|c| c.is_ascii_uppercase()) {
            idents.push(regex::escape(item));
        }
    }
    let mods: Vec<String> = LOCALIZING_MODIFIERS
        .iter()
        .map(|s| regex::escape(s))
        .collect();
    let pattern = format!(
        r"(?:\b(?:{})|\.(?:{}))\(\s*([a-z][A-Za-z0-9]*)\s*[,)]",
        idents.join("|"),
        mods.join("|")
    );
    Regex::new(&pattern).unwrap()
}

fn strip_comment_delims(text: &str) -> &str {
    let s = text.trim();
    if let Some(rest) = s.strip_prefix("///") {
        return rest.trim();
    }
    if let Some(rest) = s.strip_prefix("//") {
        return rest.trim();
    }
    if let Some(rest) = s.strip_prefix("/*") {
        return rest.strip_suffix("*/").unwrap_or(rest).trim();
    }
    s
}

/// Reconstructs top-level string literals on each line from lexer tokens,
/// preserving `\(...)` interpolations even when they contain nested quotes (e.g. `?? ""`).
fn string_literals_from_tokens(tokens: &[crate::lexer::Token]) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut interp_depth = 0usize;

    while i < tokens.len() {
        let tok = &tokens[i];
        match tok.kind {
            TokenKind::StringSegment if interp_depth == 0 => {
                let line = tok.line;
                let col = tok.col;
                let mut combined = tok.text.clone();
                let mut j = i + 1;
                let mut local_depth = 0usize;
                while j < tokens.len() {
                    let t = &tokens[j];
                    match t.kind {
                        TokenKind::StringInterpStart => {
                            local_depth += 1;
                            combined.push_str(&t.text);
                            j += 1;
                        }
                        TokenKind::StringInterpEnd if local_depth > 0 => {
                            local_depth -= 1;
                            combined.push_str(&t.text);
                            j += 1;
                            // Continue into trailing StringSegment if present
                            if local_depth == 0
                                && j < tokens.len()
                                && tokens[j].kind == TokenKind::StringSegment
                            {
                                combined.push_str(&tokens[j].text);
                                j += 1;
                                // Another interpolation may immediately follow
                                if j < tokens.len()
                                    && tokens[j].kind == TokenKind::StringInterpStart
                                {
                                    continue;
                                }
                                break;
                            }
                        }
                        TokenKind::StringSegment if local_depth == 0 => {
                            break;
                        }
                        _ if local_depth > 0 => {
                            if t.kind == TokenKind::StringSegment {
                                combined.push('"');
                                combined.push_str(&t.text);
                                combined.push('"');
                            } else {
                                combined.push_str(&t.text);
                            }
                            j += 1;
                        }
                        _ => break,
                    }
                }
                // Only emit single-line literals here; multiline strings are skipped separately
                if !combined.contains('\n') {
                    out.push((line, col, combined));
                }
                i = j;
            }
            TokenKind::StringInterpStart => {
                interp_depth += 1;
                i += 1;
            }
            TokenKind::StringInterpEnd => {
                interp_depth = interp_depth.saturating_sub(1);
                i += 1;
            }
            _ => i += 1,
        }
    }

    out
}

pub fn check(
    config: &Config,
    files: &[&SwiftFile],
    catalog_keys: &HashSet<String>,
) -> Vec<Diagnostic> {
    if !config.is_category_enabled(Category::Strings) {
        return Vec::new();
    }

    static VERBATIM_RE: OnceLock<Regex> = OnceLock::new();
    static DECL_RE: OnceLock<Regex> = OnceLock::new();
    static INFERRED_RE: OnceLock<Regex> = OnceLock::new();
    static TYPE_HEADER_RE: OnceLock<Regex> = OnceLock::new();
    static IMPORT_RE: OnceLock<Regex> = OnceLock::new();

    let verbatim_re = VERBATIM_RE.get_or_init(|| {
        Regex::new(r#"\bText\(\s*verbatim:\s*"((?:[^"\\\n]|\\.)*)"\s*\)"#).unwrap()
    });
    let decl_re = DECL_RE.get_or_init(|| {
        Regex::new(r"\b(?:let|var|_)?\s*\b([a-zA-Z0-9]+)\s*:\s*(String|LocalizedString\w*)\b")
            .unwrap()
    });
    let inferred_re = INFERRED_RE
        .get_or_init(|| Regex::new(r#"\b(?:let|var)\s+([a-zA-Z0-9]+)\s*=\s*""#).unwrap());
    let type_header_re = TYPE_HEADER_RE.get_or_init(|| {
        Regex::new(
            r"^(?:public |private |internal |fileprivate |final )*(?:struct|class|enum|actor)\s+",
        )
        .unwrap()
    });
    let import_re = IMPORT_RE.get_or_init(|| Regex::new(r"^\s*import\s+").unwrap());

    let cfg = &config.strings;
    let ui_paths = config.effective_ui_paths();
    let comment_paths = config.effective_comment_paths();
    let ui_globs = compile_globs(ui_paths);
    let comment_globs = compile_globs(comment_paths);
    let skip_files: HashSet<&str> = cfg.skip_ui_files.iter().map(String::as_str).collect();

    let ui_call_re = build_ui_call_regex(&cfg.extra_ui_calls);
    let localizing_ident_re = build_localizing_ident_regex(&cfg.extra_ui_calls);

    let mut non_ui_patterns: Vec<Regex> = vec![
        Regex::new(r#"\bLogger\(|\b\w*[Ll]og(?:ger)?\.\w+\(|\blastError\s*=|\bcase\s+\w+\s*=\s*""#)
            .unwrap(),
        Regex::new(r"\bassert\(|\bassertionFailure\(|\bprecondition\(|\bfatalError\(").unwrap(),
        Regex::new(r"\bFailure\(|\bNSPredicate\(|\bdebugDescription:|#Preview\(").unwrap(),
    ];
    for pat in &cfg.non_ui_line_patterns {
        if let Ok(re) = Regex::new(pat) {
            non_ui_patterns.push(re);
        }
    }

    let sev_forbidden = config.severity_for("strings/forbidden-ignore", Category::Strings);
    let sev_comment_lang = config.severity_for("strings/comment-language", Category::Strings);
    let sev_comment_len = config.severity_for("strings/comment-length", Category::Strings);
    let sev_unlocalized = config.severity_for("strings/unlocalized-label", Category::Strings);
    let sev_verbatim = config.severity_for("strings/verbatim-static", Category::Strings);
    let sev_bare_string =
        config.severity_for("strings/bare-string-in-localizing-api", Category::Strings);

    let has_catalogs = !config.i18n.catalogs.is_empty();
    let mut diags = Vec::new();

    for file in files {
        let in_ui = file_matches_dir_or_glob(&file.rel_path, ui_paths, &ui_globs);
        let in_comments = file_matches_dir_or_glob(&file.rel_path, comment_paths, &comment_globs);
        if !in_ui && !in_comments {
            continue;
        }

        // Forbidden ignore markers (e.g. i18n-ignore)
        if in_comments && sev_forbidden != Severity::Off {
            for fm in &file.suppressions.forbidden_markers {
                diags.push(Diagnostic::new(
                    &file.path,
                    fm.line,
                    fm.col,
                    "strings/forbidden-ignore",
                    Category::Strings,
                    sev_forbidden,
                    format!(
                        "`{}` is forbidden; localize all labels or use Text(verbatim:) for dynamic data",
                        fm.marker
                    ),
                ));
            }
        }

        // Comment language & optional max comment block length
        if in_comments {
            let mut consecutive_start = 0usize;
            let mut consecutive_count = 0usize;
            let mut last_comment_line = 0usize;

            for tok in &file.tokens {
                if !matches!(tok.kind, TokenKind::LineComment | TokenKind::BlockComment) {
                    continue;
                }

                if let Some(ref expected) = cfg.comment_language {
                    if sev_comment_lang != Severity::Off
                        && !file.suppressions.is_suppressed(
                            tok.line,
                            "strings/comment-language",
                            Category::Strings,
                        )
                    {
                        let body = strip_comment_delims(&tok.text);
                        if !body.is_empty() && !matches_expected_language(body, expected, true) {
                            let preview: String = body.chars().take(80).collect();
                            diags.push(Diagnostic::new(
                                &file.path,
                                tok.line,
                                tok.col,
                                "strings/comment-language",
                                Category::Strings,
                                sev_comment_lang,
                                format!("comment must be in `{}`: {}", expected, preview),
                            ));
                        }
                    }
                }

                if let Some(max_lines) = cfg.max_comment_lines {
                    if tok.kind == TokenKind::LineComment {
                        if last_comment_line > 0 && tok.line == last_comment_line + 1 {
                            consecutive_count += 1;
                        } else {
                            if consecutive_count > max_lines && sev_comment_len != Severity::Off {
                                diags.push(Diagnostic::new(
                                    &file.path,
                                    consecutive_start,
                                    1,
                                    "strings/comment-length",
                                    Category::Strings,
                                    sev_comment_len,
                                    format!(
                                        "comment block has {} lines (max {})",
                                        consecutive_count, max_lines
                                    ),
                                ));
                            }
                            consecutive_start = tok.line;
                            consecutive_count = 1;
                        }
                        last_comment_line = tok.line;
                    }
                }
            }
            if let Some(max_lines) = cfg.max_comment_lines {
                if consecutive_count > max_lines && sev_comment_len != Severity::Off {
                    diags.push(Diagnostic::new(
                        &file.path,
                        consecutive_start,
                        1,
                        "strings/comment-length",
                        Category::Strings,
                        sev_comment_len,
                        format!(
                            "comment block has {} lines (max {})",
                            consecutive_count, max_lines
                        ),
                    ));
                }
            }
        }

        if !in_ui || skip_files.contains(file.file_name.as_str()) || !has_catalogs {
            continue;
        }

        let mut literals_by_line: HashMap<usize, Vec<(usize, String)>> = HashMap::new();
        for (line, col, raw) in string_literals_from_tokens(&file.tokens) {
            literals_by_line.entry(line).or_default().push((col, raw));
        }

        let mut declared: HashMap<String, String> = HashMap::new();
        let mut in_multiline_string = false;

        for (idx, code_line) in file.code_lines.iter().enumerate() {
            let line_no = idx + 1;
            let trimmed = code_line.trim_start();

            if in_multiline_string {
                if code_line.contains("\"\"\"") {
                    in_multiline_string = false;
                }
                continue;
            }
            if code_line.matches("\"\"\"").count() % 2 == 1 {
                in_multiline_string = true;
                continue;
            }
            if trimmed.is_empty() {
                continue;
            }

            if type_header_re.is_match(trimmed) {
                declared.clear();
            }
            for cap in decl_re.captures_iter(code_line) {
                declared.insert(cap[1].to_string(), cap[2].to_string());
            }
            for cap in inferred_re.captures_iter(code_line) {
                declared
                    .entry(cap[1].to_string())
                    .or_insert_with(|| "String".to_string());
            }

            if non_ui_patterns.iter().any(|re| re.is_match(code_line)) {
                continue;
            }

            // Text(verbatim: "Static")
            if sev_verbatim != Severity::Off
                && !file.suppressions.is_suppressed(
                    line_no,
                    "strings/verbatim-static",
                    Category::Strings,
                )
            {
                for cap in verbatim_re.captures_iter(code_line) {
                    let raw_val = &cap[1];
                    let stripped = unescape_swift(&strip_interpolations(raw_val));
                    let stripped = stripped.trim();
                    if !stripped.is_empty() && !is_static_verbatim_ok(stripped) {
                        let val = unescape_swift(raw_val);
                        diags.push(Diagnostic::new(
                            &file.path,
                            line_no,
                            cap.get(0).unwrap().start() + 1,
                            "strings/verbatim-static",
                            Category::Strings,
                            sev_verbatim,
                            format!(
                                "Text(verbatim: \"{}\") bypasses localization; use Text(\"{}\") and translate in catalog",
                                val, val
                            ),
                        ));
                    }
                }
            }

            // Unlocalized string literal check (token-reconstructed, handles nested quotes in \(...))
            if sev_unlocalized != Severity::Off
                && (ui_call_re.is_match(code_line) || !import_re.is_match(code_line))
                && !file.suppressions.is_suppressed(
                    line_no,
                    "strings/unlocalized-label",
                    Category::Strings,
                )
            {
                if let Some(lits) = literals_by_line.get(&line_no) {
                    for (col, raw) in lits {
                        let byte_col = col.saturating_sub(1);
                        let char_start = code_line
                            .char_indices()
                            .nth(byte_col.saturating_sub(1))
                            .map(|(i, _)| i)
                            .unwrap_or(0);
                        let before_start = code_line[..char_start]
                            .char_indices()
                            .rev()
                            .nth(24)
                            .map(|(i, _)| i)
                            .unwrap_or(0);
                        let approx_end = code_line
                            .char_indices()
                            .nth(byte_col + raw.chars().count() + 2)
                            .map(|(i, _)| i)
                            .unwrap_or(code_line.len());
                        if before_start < approx_end
                            && verbatim_re.is_match(&code_line[before_start..approx_end])
                        {
                            continue;
                        }
                        if raw.starts_with(' ') && raw.contains("SELECT") {
                            continue;
                        }
                        let shape = normalize_format(raw);
                        if is_copy(&shape) {
                            let unesc = unescape_swift(&shape);
                            if !catalog_keys.contains(&unesc) {
                                let display = unesc.replace(SLOT, "…");
                                diags.push(Diagnostic::new(
                                    &file.path,
                                    line_no,
                                    *col,
                                    "strings/unlocalized-label",
                                    Category::Strings,
                                    sev_unlocalized,
                                    format!("not a catalog key — \"{}\"", display),
                                ));
                            }
                        }
                    }
                }
            }

            // Bare String passed to localizing API
            if sev_bare_string != Severity::Off
                && !file.suppressions.is_suppressed(
                    line_no,
                    "strings/bare-string-in-localizing-api",
                    Category::Strings,
                )
            {
                for cap in localizing_ident_re.captures_iter(code_line) {
                    let name = &cap[1];
                    if declared.get(name).map(String::as_str) == Some("String") {
                        diags.push(Diagnostic::new(
                            &file.path,
                            line_no,
                            cap.get(1).unwrap().start() + 1,
                            "strings/bare-string-in-localizing-api",
                            Category::Strings,
                            sev_bare_string,
                            format!(
                                "passes bare String `{}` to a localizing API; declare as LocalizedStringKey or wrap dynamic data in Text(verbatim: {})",
                                name, name
                            ),
                        ));
                    }
                }
            }
        }
    }

    diags
}
