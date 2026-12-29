use crate::checkers::i18n::{normalize_format, SLOT};
use crate::config::Config;
use crate::diagnostic::{Category, Diagnostic, Severity};
use crate::files::{compile_globs, file_matches_dir_or_glob};
use crate::lang::matches_expected_language;
use crate::lexer::{SwiftFile, Token, TokenKind};
use globset::GlobSet;
use regex::{Regex, RegexSet};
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
    if !value.contains('\\') {
        return value.to_string();
    }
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
    if !value.contains("\\(") {
        return value.to_string();
    }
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

/// Reconstructs top-level single-line string literals from lexer tokens,
/// preserving `\(...)` interpolations even when they contain nested quotes (e.g. `?? ""`).
fn string_literals_from_tokens(src: &str, tokens: &[Token]) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    let mut i = 0;
    let mut interp_depth = 0usize;

    while i < tokens.len() {
        let tok = &tokens[i];
        match tok.kind {
            TokenKind::StringSegment if interp_depth == 0 => {
                let line = tok.line;
                let col = tok.col;
                let mut combined = tok.text(src).to_string();
                let mut j = i + 1;
                let mut local_depth = 0usize;
                while j < tokens.len() {
                    let t = &tokens[j];
                    match t.kind {
                        TokenKind::StringInterpStart => {
                            local_depth += 1;
                            combined.push_str(t.text(src));
                            j += 1;
                        }
                        TokenKind::StringInterpEnd if local_depth > 0 => {
                            local_depth -= 1;
                            combined.push_str(t.text(src));
                            j += 1;
                            if local_depth == 0
                                && j < tokens.len()
                                && tokens[j].kind == TokenKind::StringSegment
                            {
                                combined.push_str(tokens[j].text(src));
                                j += 1;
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
                                combined.push_str(t.text(src));
                                combined.push('"');
                            } else {
                                combined.push_str(t.text(src));
                            }
                            j += 1;
                        }
                        _ => break,
                    }
                }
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

struct StaticStringRegexes {
    verbatim: Regex,
    decl: Regex,
    inferred: Regex,
    type_header: Regex,
    import: Regex,
}

fn static_regexes() -> &'static StaticStringRegexes {
    static RE: OnceLock<StaticStringRegexes> = OnceLock::new();
    RE.get_or_init(|| StaticStringRegexes {
        verbatim: Regex::new(r#"\bText\(\s*verbatim:\s*"((?:[^"\\\n]|\\.)*)"\s*\)"#).unwrap(),
        decl: Regex::new(
            r"\b(?:let|var|_)?\s*\b([a-zA-Z0-9]+)\s*:\s*(String|LocalizedString\w*)\b",
        )
        .unwrap(),
        inferred: Regex::new(r#"\b(?:let|var)\s+([a-zA-Z0-9]+)\s*=\s*""#).unwrap(),
        type_header: Regex::new(
            r"^(?:public |private |internal |fileprivate |final )*(?:struct|class|enum|actor)\s+",
        )
        .unwrap(),
        import: Regex::new(r"^\s*import\s+").unwrap(),
    })
}

pub struct StringsContext<'a> {
    config: &'a Config,
    catalog_keys: &'a HashSet<String>,
    ui_paths: &'a [String],
    comment_paths: &'a [String],
    ui_globs: GlobSet,
    comment_globs: GlobSet,
    skip_files: HashSet<&'a str>,
    ui_call_re: Regex,
    localizing_ident_re: Regex,
    non_ui_set: RegexSet,
    sev_forbidden: Severity,
    sev_comment_lang: Severity,
    sev_comment_len: Severity,
    sev_unlocalized: Severity,
    sev_verbatim: Severity,
    sev_bare_string: Severity,
    has_catalogs: bool,
}

impl<'a> StringsContext<'a> {
    pub fn new(config: &'a Config, catalog_keys: &'a HashSet<String>) -> Option<Self> {
        if !config.is_category_enabled(Category::Strings) {
            return None;
        }
        let cfg = &config.strings;
        let ui_paths = config.effective_ui_paths();
        let comment_paths = config.effective_comment_paths();

        let mut non_ui_pats: Vec<&str> = vec![
            r#"\bLogger\(|\b\w*[Ll]og(?:ger)?\.\w+\(|\blastError\s*=|\bcase\s+\w+\s*=\s*""#,
            r"\bassert\(|\bassertionFailure\(|\bprecondition\(|\bfatalError\(",
            r"\bFailure\(|\bNSPredicate\(|\bdebugDescription:|#Preview\(",
        ];
        for pat in &cfg.non_ui_line_patterns {
            if Regex::new(pat).is_ok() {
                non_ui_pats.push(pat.as_str());
            }
        }
        let non_ui_set = RegexSet::new(non_ui_pats).unwrap_or_else(|_| RegexSet::empty());

        Some(Self {
            config,
            catalog_keys,
            ui_paths,
            comment_paths,
            ui_globs: compile_globs(ui_paths),
            comment_globs: compile_globs(comment_paths),
            skip_files: cfg.skip_ui_files.iter().map(String::as_str).collect(),
            ui_call_re: build_ui_call_regex(&cfg.extra_ui_calls),
            localizing_ident_re: build_localizing_ident_regex(&cfg.extra_ui_calls),
            non_ui_set,
            sev_forbidden: config.severity_for("strings/forbidden-ignore", Category::Strings),
            sev_comment_lang: config.severity_for("strings/comment-language", Category::Strings),
            sev_comment_len: config.severity_for("strings/comment-length", Category::Strings),
            sev_unlocalized: config.severity_for("strings/unlocalized-label", Category::Strings),
            sev_verbatim: config.severity_for("strings/verbatim-static", Category::Strings),
            sev_bare_string: config
                .severity_for("strings/bare-string-in-localizing-api", Category::Strings),
            has_catalogs: !config.i18n.catalogs.is_empty(),
        })
    }

    pub fn check_file(&self, file: &SwiftFile, diags: &mut Vec<Diagnostic>) {
        let cfg = &self.config.strings;
        let in_ui = file_matches_dir_or_glob(&file.rel_path, self.ui_paths, &self.ui_globs);
        let in_comments =
            file_matches_dir_or_glob(&file.rel_path, self.comment_paths, &self.comment_globs);
        if !in_ui && !in_comments {
            return;
        }

        // Forbidden ignore markers (e.g. i18n-ignore)
        if in_comments && self.sev_forbidden != Severity::Off {
            for fm in &file.suppressions.forbidden_markers {
                diags.push(Diagnostic::new(
                    &file.path,
                    fm.line,
                    fm.col,
                    "strings/forbidden-ignore",
                    Category::Strings,
                    self.sev_forbidden,
                    format!(
                        "`{}` is forbidden; localize all labels or use Text(verbatim:) for dynamic data",
                        fm.marker
                    ),
                ));
            }
        }

        // Comment language & optional max comment block length
        if in_comments
            && ((cfg.comment_language.is_some() && self.sev_comment_lang != Severity::Off)
                || (cfg.max_comment_lines.is_some() && self.sev_comment_len != Severity::Off))
        {
            let mut consecutive_start = 0usize;
            let mut consecutive_count = 0usize;
            let mut last_comment_line = 0usize;

            for tok in &file.tokens {
                if !matches!(tok.kind, TokenKind::LineComment | TokenKind::BlockComment) {
                    continue;
                }

                if let Some(ref expected) = cfg.comment_language {
                    if self.sev_comment_lang != Severity::Off
                        && !file.suppressions.is_suppressed(
                            tok.line,
                            "strings/comment-language",
                            Category::Strings,
                        )
                    {
                        let body = strip_comment_delims(file.token_text(tok));
                        if !body.is_empty() && !matches_expected_language(body, expected, true) {
                            let preview: String = body.chars().take(80).collect();
                            diags.push(Diagnostic::new(
                                &file.path,
                                tok.line,
                                tok.col,
                                "strings/comment-language",
                                Category::Strings,
                                self.sev_comment_lang,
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
                            if consecutive_count > max_lines
                                && self.sev_comment_len != Severity::Off
                            {
                                diags.push(Diagnostic::new(
                                    &file.path,
                                    consecutive_start,
                                    1,
                                    "strings/comment-length",
                                    Category::Strings,
                                    self.sev_comment_len,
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
                if consecutive_count > max_lines && self.sev_comment_len != Severity::Off {
                    diags.push(Diagnostic::new(
                        &file.path,
                        consecutive_start,
                        1,
                        "strings/comment-length",
                        Category::Strings,
                        self.sev_comment_len,
                        format!(
                            "comment block has {} lines (max {})",
                            consecutive_count, max_lines
                        ),
                    ));
                }
            }
        }

        if !in_ui || self.skip_files.contains(file.file_name.as_str()) || !self.has_catalogs {
            return;
        }

        if self.sev_unlocalized == Severity::Off
            && self.sev_verbatim == Severity::Off
            && self.sev_bare_string == Severity::Off
        {
            return;
        }

        let regexes = static_regexes();
        let mut literals_by_line: HashMap<usize, Vec<(usize, String)>> = HashMap::new();
        if self.sev_unlocalized != Severity::Off {
            for (line, col, raw) in string_literals_from_tokens(&file.content, &file.tokens) {
                literals_by_line.entry(line).or_default().push((col, raw));
            }
        }

        let mut declared: HashMap<String, String> = HashMap::new();
        let mut in_multiline_string = false;

        for (idx, code_line) in file.code_lines_iter().enumerate() {
            let line_no = idx + 1;
            let trimmed = code_line.trim_start();

            if in_multiline_string {
                if code_line.contains("\"\"\"") {
                    in_multiline_string = false;
                }
                continue;
            }
            if code_line.contains("\"\"\"") && code_line.matches("\"\"\"").count() % 2 == 1 {
                in_multiline_string = true;
                continue;
            }
            if trimmed.is_empty() {
                continue;
            }

            if self.sev_bare_string != Severity::Off {
                if (trimmed.contains("struct ")
                    || trimmed.contains("class ")
                    || trimmed.contains("enum ")
                    || trimmed.contains("actor "))
                    && regexes.type_header.is_match(trimmed)
                {
                    declared.clear();
                }
                if code_line.contains("String") {
                    for cap in regexes.decl.captures_iter(code_line) {
                        declared.insert(cap[1].to_string(), cap[2].to_string());
                    }
                }
                if code_line.contains('"')
                    && (code_line.contains("let ") || code_line.contains("var "))
                {
                    for cap in regexes.inferred.captures_iter(code_line) {
                        declared
                            .entry(cap[1].to_string())
                            .or_insert_with(|| "String".to_string());
                    }
                }
            }

            if self.non_ui_set.is_match(code_line) {
                continue;
            }

            // Text(verbatim: "Static")
            if self.sev_verbatim != Severity::Off
                && code_line.contains("verbatim:")
                && !file.suppressions.is_suppressed(
                    line_no,
                    "strings/verbatim-static",
                    Category::Strings,
                )
            {
                for cap in regexes.verbatim.captures_iter(code_line) {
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
                            self.sev_verbatim,
                            format!(
                                "Text(verbatim: \"{}\") bypasses localization; use Text(\"{}\") and translate in catalog",
                                val, val
                            ),
                        ));
                    }
                }
            }

            // Unlocalized string literal check (token-reconstructed, handles nested quotes in \(...))
            if self.sev_unlocalized != Severity::Off {
                if let Some(lits) = literals_by_line.get(&line_no) {
                    if (!regexes.import.is_match(code_line) || self.ui_call_re.is_match(code_line))
                        && !file.suppressions.is_suppressed(
                            line_no,
                            "strings/unlocalized-label",
                            Category::Strings,
                        )
                    {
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
                                && regexes
                                    .verbatim
                                    .is_match(&code_line[before_start..approx_end])
                            {
                                continue;
                            }
                            if raw.starts_with(' ') && raw.contains("SELECT") {
                                continue;
                            }
                            let shape = normalize_format(raw);
                            if is_copy(&shape) {
                                let unesc = unescape_swift(&shape);
                                if !self.catalog_keys.contains(&unesc) {
                                    let display = unesc.replace(SLOT, "…");
                                    diags.push(Diagnostic::new(
                                        &file.path,
                                        line_no,
                                        *col,
                                        "strings/unlocalized-label",
                                        Category::Strings,
                                        self.sev_unlocalized,
                                        format!("not a catalog key — \"{}\"", display),
                                    ));
                                }
                            }
                        }
                    }
                }
            }

            // Bare String passed to localizing API
            if self.sev_bare_string != Severity::Off
                && !declared.is_empty()
                && code_line.contains('(')
                && !file.suppressions.is_suppressed(
                    line_no,
                    "strings/bare-string-in-localizing-api",
                    Category::Strings,
                )
            {
                for cap in self.localizing_ident_re.captures_iter(code_line) {
                    let name = &cap[1];
                    if declared.get(name).map(String::as_str) == Some("String") {
                        diags.push(Diagnostic::new(
                            &file.path,
                            line_no,
                            cap.get(1).unwrap().start() + 1,
                            "strings/bare-string-in-localizing-api",
                            Category::Strings,
                            self.sev_bare_string,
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
}

pub fn check(
    config: &Config,
    files: &[&SwiftFile],
    catalog_keys: &HashSet<String>,
) -> Vec<Diagnostic> {
    let Some(ctx) = StringsContext::new(config, catalog_keys) else {
        return Vec::new();
    };
    let mut diags = Vec::new();
    for file in files {
        ctx.check_file(file, &mut diags);
    }
    diags
}
