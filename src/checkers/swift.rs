use crate::config::Config;
use crate::diagnostic::{Category, Diagnostic, Severity};
use crate::files::{compile_globs, file_matches_dir_or_glob};
use crate::lexer::{SwiftFile, Token, TokenKind};
use regex::Regex;
use std::sync::OnceLock;

/// Returns true if token at `sig_pos` is a postfix force-unwrap `!` (not `!=`, not prefix `!`, not `try!`/`as!`, not IUO type).
pub fn is_force_unwrap(toks: &[Token], sig: &[usize], sig_pos: usize) -> bool {
    let tok = &toks[sig[sig_pos]];
    if tok.kind != TokenKind::Punct || tok.text != "!" {
        return false;
    }
    if sig_pos == 0 {
        return false;
    }
    let prev = &toks[sig[sig_pos - 1]];
    // Must be immediately adjacent (no whitespace between expression and `!`)
    if prev.end != tok.start {
        return false;
    }
    // Exclude `try!` and `as!` (handled by their own rules)
    if prev.kind == TokenKind::Ident && matches!(prev.text.as_str(), "try" | "as") {
        return false;
    }
    // Must follow an identifier, closing paren/bracket, or string segment
    let valid_prev = matches!(prev.kind, TokenKind::Ident | TokenKind::StringSegment)
        || (prev.kind == TokenKind::Punct && matches!(prev.text.as_str(), ")" | "]" | "}"));
    if !valid_prev {
        return false;
    }
    // Exclude `!=` / `!==`
    if sig_pos + 1 < sig.len() {
        let next = &toks[sig[sig_pos + 1]];
        if next.start == tok.end && next.kind == TokenKind::Punct && next.text == "=" {
            return false;
        }
    }
    // Exclude IBOutlet / IUO type annotations like `var foo: String!` or `-> Int!`
    if sig_pos >= 2 {
        let prev2 = &toks[sig[sig_pos - 2]];
        if prev2.kind == TokenKind::Punct && prev2.text == ":" {
            return false;
        }
        if prev2.kind == TokenKind::Punct && prev2.text == ">" && sig_pos >= 3 {
            let prev3 = &toks[sig[sig_pos - 3]];
            if prev3.kind == TokenKind::Punct && prev3.text == "-" {
                return false;
            }
        }
    }
    // Exclude IBOutlet / `let x: Foo!` with generic or dotted type name on same line before `=` or newline
    if prev.kind == TokenKind::Ident
        && prev
            .text
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_uppercase())
    {
        let next_is_member_or_call = sig_pos + 1 < sig.len()
            && toks[sig[sig_pos + 1]].start == tok.end
            && matches!(toks[sig[sig_pos + 1]].text.as_str(), "." | "(" | "[");
        if !next_is_member_or_call {
            return false;
        }
    }
    true
}

pub fn check(config: &Config, files: &[&SwiftFile]) -> Vec<Diagnostic> {
    if !config.is_category_enabled(Category::Swift) {
        return Vec::new();
    }

    static TODO_RE: OnceLock<Regex> = OnceLock::new();
    static DISPATCH_MAIN_RE: OnceLock<Regex> = OnceLock::new();
    static ANY_VIEW_RE: OnceLock<Regex> = OnceLock::new();
    static UNCHECKED_RE: OnceLock<Regex> = OnceLock::new();
    static FATAL_RE: OnceLock<Regex> = OnceLock::new();
    static TYPE_DECL_RE: OnceLock<Regex> = OnceLock::new();
    static FUNC_DECL_RE: OnceLock<Regex> = OnceLock::new();

    let todo_re = TODO_RE.get_or_init(|| Regex::new(r"\b(TODO|FIXME|HACK)\s*:").unwrap());
    let dispatch_re =
        DISPATCH_MAIN_RE.get_or_init(|| Regex::new(r"\bDispatchQueue\.main\.async\b").unwrap());
    let any_view_re = ANY_VIEW_RE.get_or_init(|| Regex::new(r"\bAnyView\s*\(").unwrap());
    let unchecked_re = UNCHECKED_RE.get_or_init(|| {
        Regex::new(r"@unchecked\s+Sendable\b|\bnonisolated\s*\(\s*unsafe\s*\)").unwrap()
    });
    let fatal_re = FATAL_RE.get_or_init(|| Regex::new(r"\bfatalError\s*\(").unwrap());
    let type_decl_re = TYPE_DECL_RE.get_or_init(|| {
        Regex::new(r"^\s*(?:public |private |internal |fileprivate |open |final |indirect |actor )*(?:struct|class|enum|actor)\s+(\w+)").unwrap()
    });
    let func_decl_re = FUNC_DECL_RE.get_or_init(|| {
        Regex::new(r"^\s*(?:@\w+(?:\([^)]*\))?\s+)*(?:public |private |internal |fileprivate |open |static |class |override |mutating |nonmutating |nonisolated |final )*func\s+(\w+)").unwrap()
    });

    let cfg = &config.swift;
    let paths = config.effective_swift_paths();
    let globs = compile_globs(paths);

    let sev_force_try = config.severity_for("swift/force-try", Category::Swift);
    let sev_force_cast = config.severity_for("swift/force-cast", Category::Swift);
    let sev_force_unwrap = config.severity_for("swift/force-unwrap", Category::Swift);
    let sev_fatal = config.severity_for("swift/fatal-error", Category::Swift);
    let sev_empty_catch = config.severity_for("swift/empty-catch", Category::Swift);
    let sev_dispatch = config.severity_for("swift/dispatch-main", Category::Swift);
    let sev_any_view = config.severity_for("swift/any-view", Category::Swift);
    let sev_unchecked = config.severity_for("swift/unchecked-concurrency", Category::Swift);
    let sev_file_len = config.severity_for("swift/file-length", Category::Swift);
    let sev_func_len = config.severity_for("swift/function-length", Category::Swift);
    let sev_type_len = config.severity_for("swift/type-length", Category::Swift);
    let sev_todo = config.severity_for("swift/todo-comment", Category::Swift);

    let mut diags = Vec::new();

    for file in files {
        if !file_matches_dir_or_glob(&file.rel_path, paths, &globs) {
            continue;
        }

        // File length
        if cfg.max_file_lines > 0
            && sev_file_len != Severity::Off
            && file.line_count() > cfg.max_file_lines
            && !file
                .suppressions
                .is_suppressed(1, "swift/file-length", Category::Swift)
        {
            diags.push(Diagnostic::new(
                &file.path,
                1,
                1,
                "swift/file-length",
                Category::Swift,
                sev_file_len,
                format!(
                    "file has {} lines (max {})",
                    file.line_count(),
                    cfg.max_file_lines
                ),
            ));
        }

        // TODO / FIXME / HACK comments
        if sev_todo != Severity::Off {
            for tok in &file.tokens {
                if !matches!(tok.kind, TokenKind::LineComment | TokenKind::BlockComment) {
                    continue;
                }
                if let Some(cap) = todo_re.captures(&tok.text) {
                    if !file.suppressions.is_suppressed(
                        tok.line,
                        "swift/todo-comment",
                        Category::Swift,
                    ) {
                        diags.push(Diagnostic::new(
                            &file.path,
                            tok.line,
                            tok.col,
                            "swift/todo-comment",
                            Category::Swift,
                            sev_todo,
                            format!("{} comment remaining", &cap[1]),
                        ));
                    }
                }
            }
        }

        // Token-based checks: force-try, force-cast, force-unwrap, empty-catch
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

            if tok.kind == TokenKind::Punct && tok.text == "!" && pos > 0 {
                let prev = &toks[sig[pos - 1]];
                if prev.end == tok.start && prev.kind == TokenKind::Ident && prev.text == "try" {
                    if sev_force_try != Severity::Off
                        && !file.suppressions.is_suppressed(
                            prev.line,
                            "swift/force-try",
                            Category::Swift,
                        )
                    {
                        diags.push(Diagnostic::new(
                            &file.path,
                            prev.line,
                            prev.col,
                            "swift/force-try",
                            Category::Swift,
                            sev_force_try,
                            "avoid `try!` — handle the error explicitly",
                        ));
                    }
                    continue;
                }
                if prev.end == tok.start && prev.kind == TokenKind::Ident && prev.text == "as" {
                    if sev_force_cast != Severity::Off
                        && !file.suppressions.is_suppressed(
                            prev.line,
                            "swift/force-cast",
                            Category::Swift,
                        )
                    {
                        diags.push(Diagnostic::new(
                            &file.path,
                            prev.line,
                            prev.col,
                            "swift/force-cast",
                            Category::Swift,
                            sev_force_cast,
                            "avoid `as!` — use `as?` with safe fallback",
                        ));
                    }
                    continue;
                }
                if sev_force_unwrap != Severity::Off
                    && is_force_unwrap(toks, &sig, pos)
                    && !file.suppressions.is_suppressed(
                        tok.line,
                        "swift/force-unwrap",
                        Category::Swift,
                    )
                {
                    diags.push(Diagnostic::new(
                        &file.path,
                        tok.line,
                        tok.col,
                        "swift/force-unwrap",
                        Category::Swift,
                        sev_force_unwrap,
                        "avoid force-unwrap `!` — unwrap safely with `guard let` / `if let`",
                    ));
                }
            }

            // Empty catch block: `catch ... { }` with no tokens and no comments inside
            if sev_empty_catch != Severity::Off
                && tok.kind == TokenKind::Ident
                && tok.text == "catch"
            {
                let mut j = pos + 1;
                while j < sig.len() && toks[sig[j]].text != "{" && toks[sig[j]].text != ";" {
                    j += 1;
                }
                if j + 1 < sig.len() && toks[sig[j]].text == "{" && toks[sig[j + 1]].text == "}" {
                    let open_idx = sig[j];
                    let close_idx = sig[j + 1];
                    let has_comment_inside = toks[open_idx + 1..close_idx].iter().any(|t| {
                        matches!(t.kind, TokenKind::LineComment | TokenKind::BlockComment)
                    });
                    if !has_comment_inside
                        && !file.suppressions.is_suppressed(
                            tok.line,
                            "swift/empty-catch",
                            Category::Swift,
                        )
                    {
                        diags.push(Diagnostic::new(
                            &file.path,
                            tok.line,
                            tok.col,
                            "swift/empty-catch",
                            Category::Swift,
                            sev_empty_catch,
                            "empty `catch` block silently swallows error",
                        ));
                    }
                }
            }
        }

        // Line-based checks
        for (idx, code_line) in file.code_lines.iter().enumerate() {
            let line_no = idx + 1;

            if sev_fatal != Severity::Off
                && fatal_re.is_match(code_line)
                && !file
                    .suppressions
                    .is_suppressed(line_no, "swift/fatal-error", Category::Swift)
            {
                diags.push(Diagnostic::new(
                    &file.path,
                    line_no,
                    1,
                    "swift/fatal-error",
                    Category::Swift,
                    sev_fatal,
                    "avoid `fatalError(...)` in production code",
                ));
            }

            if sev_dispatch != Severity::Off
                && dispatch_re.is_match(code_line)
                && !file
                    .suppressions
                    .is_suppressed(line_no, "swift/dispatch-main", Category::Swift)
            {
                diags.push(Diagnostic::new(
                    &file.path,
                    line_no,
                    1,
                    "swift/dispatch-main",
                    Category::Swift,
                    sev_dispatch,
                    "prefer `@MainActor` / Swift Concurrency over `DispatchQueue.main.async`",
                ));
            }

            if sev_any_view != Severity::Off
                && any_view_re.is_match(code_line)
                && !file
                    .suppressions
                    .is_suppressed(line_no, "swift/any-view", Category::Swift)
            {
                diags.push(Diagnostic::new(
                    &file.path,
                    line_no,
                    1,
                    "swift/any-view",
                    Category::Swift,
                    sev_any_view,
                    "avoid `AnyView` — prefer `@ViewBuilder` or generic views",
                ));
            }

            if sev_unchecked != Severity::Off
                && unchecked_re.is_match(code_line)
                && !file.suppressions.is_suppressed(
                    line_no,
                    "swift/unchecked-concurrency",
                    Category::Swift,
                )
            {
                diags.push(Diagnostic::new(
                    &file.path,
                    line_no,
                    1,
                    "swift/unchecked-concurrency",
                    Category::Swift,
                    sev_unchecked,
                    "unchecked concurrency marker bypasses Sendable checks",
                ));
            }
        }

        // Brace-tracked type & function lengths
        if (cfg.max_type_lines > 0 && sev_type_len != Severity::Off)
            || (cfg.max_function_lines > 0 && sev_func_len != Severity::Off)
        {
            struct OpenScope {
                is_type: bool,
                name: String,
                start_line: usize,
                brace_depth: usize,
            }
            let mut brace_depth = 0usize;
            let mut pending_type: Option<(String, usize)> = None;
            let mut pending_func: Option<(String, usize)> = None;
            let mut scopes: Vec<OpenScope> = Vec::new();

            for (idx, code_line) in file.code_lines.iter().enumerate() {
                let line_no = idx + 1;
                if let Some(cap) = type_decl_re.captures(code_line) {
                    if !code_line.contains("typealias") && !code_line.contains("case ") {
                        pending_type = Some((cap[1].to_string(), line_no));
                    }
                } else if let Some(cap) = func_decl_re.captures(code_line) {
                    pending_func = Some((cap[1].to_string(), line_no));
                }

                // Count structural braces using simple scan over code_line
                let mut in_str = false;
                let mut escaped = false;
                for ch in code_line.chars() {
                    if in_str {
                        if escaped {
                            escaped = false;
                        } else if ch == '\\' {
                            escaped = true;
                        } else if ch == '"' {
                            in_str = false;
                        }
                        continue;
                    }
                    if ch == '"' {
                        in_str = true;
                        continue;
                    }
                    if ch == '{' {
                        brace_depth += 1;
                        if let Some((name, start_line)) = pending_type.take() {
                            scopes.push(OpenScope {
                                is_type: true,
                                name,
                                start_line,
                                brace_depth,
                            });
                        } else if let Some((name, start_line)) = pending_func.take() {
                            scopes.push(OpenScope {
                                is_type: false,
                                name,
                                start_line,
                                brace_depth,
                            });
                        }
                    } else if ch == '}' {
                        while let Some(last) = scopes.last() {
                            if last.brace_depth == brace_depth {
                                let scope = scopes.pop().unwrap();
                                let span = line_no.saturating_sub(scope.start_line) + 1;
                                if scope.is_type
                                    && cfg.max_type_lines > 0
                                    && sev_type_len != Severity::Off
                                    && span > cfg.max_type_lines
                                    && !file.suppressions.is_suppressed(
                                        scope.start_line,
                                        "swift/type-length",
                                        Category::Swift,
                                    )
                                {
                                    diags.push(Diagnostic::new(
                                        &file.path,
                                        scope.start_line,
                                        1,
                                        "swift/type-length",
                                        Category::Swift,
                                        sev_type_len,
                                        format!(
                                            "type `{}` spans {} lines (max {})",
                                            scope.name, span, cfg.max_type_lines
                                        ),
                                    ));
                                } else if !scope.is_type
                                    && cfg.max_function_lines > 0
                                    && sev_func_len != Severity::Off
                                    && span > cfg.max_function_lines
                                    && !file.suppressions.is_suppressed(
                                        scope.start_line,
                                        "swift/function-length",
                                        Category::Swift,
                                    )
                                {
                                    diags.push(Diagnostic::new(
                                        &file.path,
                                        scope.start_line,
                                        1,
                                        "swift/function-length",
                                        Category::Swift,
                                        sev_func_len,
                                        format!(
                                            "func `{}` spans {} lines (max {})",
                                            scope.name, span, cfg.max_function_lines
                                        ),
                                    ));
                                }
                            } else {
                                break;
                            }
                        }
                        brace_depth = brace_depth.saturating_sub(1);
                    }
                }
            }
        }
    }

    diags
}
