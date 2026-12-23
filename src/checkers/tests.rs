use crate::checkers::swift::is_force_unwrap;
use crate::config::Config;
use crate::diagnostic::{Category, Diagnostic, Severity};
use crate::files::{compile_globs, file_matches_dir_or_glob};
use crate::lexer::{SwiftFile, TokenKind};
use regex::Regex;
use std::sync::OnceLock;

pub fn check(config: &Config, files: &[&SwiftFile]) -> Vec<Diagnostic> {
    if !config.is_category_enabled(Category::Tests) {
        return Vec::new();
    }
    let test_paths = config.effective_tests_paths();
    if test_paths.is_empty() {
        return Vec::new();
    }

    static SLEEP_RE: OnceLock<Regex> = OnceLock::new();
    static DISABLED_RE: OnceLock<Regex> = OnceLock::new();
    static ASSERT_RE: OnceLock<Regex> = OnceLock::new();
    static TEST_FUNC_RE: OnceLock<Regex> = OnceLock::new();

    let sleep_re = SLEEP_RE
        .get_or_init(|| Regex::new(r"\b(?:Thread\.sleep|Task\.sleep|sleep|usleep)\s*\(").unwrap());
    let disabled_re = DISABLED_RE
        .get_or_init(|| Regex::new(r"@Test\s*\([^)]*\.disabled\b|\bXCTSkip\s*\(").unwrap());
    let default_assert_re = ASSERT_RE.get_or_init(|| {
        Regex::new(
            r"#expect\b|#require\b|\bXCTAssert\w*\b|\bXCTFail\b|\bXCTUnwrap\b|\b(?:assert|verify|check|expect)[A-Z]\w*\s*\(",
        )
        .unwrap()
    });
    let test_func_re = TEST_FUNC_RE.get_or_init(|| {
        Regex::new(r"^\s*(?:@\w+(?:\([^)]*\))?\s+)*func\s+(test\w+|\w+)\s*\(").unwrap()
    });

    let custom_asserts: Vec<Regex> = config
        .tests
        .assertion_patterns
        .iter()
        .filter_map(|p| Regex::new(p).ok())
        .collect();

    let globs = compile_globs(test_paths);
    let sev_empty = config.severity_for("tests/empty-test", Category::Tests);
    let sev_missing_assert = config.severity_for("tests/missing-assertion", Category::Tests);
    let sev_sleep = config.severity_for("tests/sleep-in-test", Category::Tests);
    let sev_disabled = config.severity_for("tests/disabled-test", Category::Tests);
    let sev_print = config.severity_for("tests/print-in-test", Category::Tests);
    let sev_unwrap = config.severity_for("tests/force-unwrap", Category::Tests);

    let mut diags = Vec::new();

    for file in files {
        if !file_matches_dir_or_glob(&file.rel_path, test_paths, &globs) {
            continue;
        }

        // Line-based checks: sleep, disabled
        for (idx, code_line) in file.code_lines.iter().enumerate() {
            let line_no = idx + 1;
            if sev_sleep != Severity::Off
                && sleep_re.is_match(code_line)
                && !file
                    .suppressions
                    .is_suppressed(line_no, "tests/sleep-in-test", Category::Tests)
            {
                diags.push(Diagnostic::new(
                    &file.path,
                    line_no,
                    1,
                    "tests/sleep-in-test",
                    Category::Tests,
                    sev_sleep,
                    "avoid sleep in tests — use deterministic waits or expectations",
                ));
            }
            if sev_disabled != Severity::Off
                && disabled_re.is_match(code_line)
                && !file
                    .suppressions
                    .is_suppressed(line_no, "tests/disabled-test", Category::Tests)
            {
                diags.push(Diagnostic::new(
                    &file.path,
                    line_no,
                    1,
                    "tests/disabled-test",
                    Category::Tests,
                    sev_disabled,
                    "disabled or skipped test",
                ));
            }
        }

        // Token checks: print / debugPrint / optional force-unwrap
        if sev_print != Severity::Off || sev_unwrap != Severity::Off {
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
                if sev_print != Severity::Off
                    && tok.kind == TokenKind::Ident
                    && matches!(tok.text.as_str(), "print" | "debugPrint")
                {
                    let prev_is_dot = pos > 0 && toks[sig[pos - 1]].text == ".";
                    let next_is_paren = pos + 1 < sig.len() && toks[sig[pos + 1]].text == "(";
                    if !prev_is_dot
                        && next_is_paren
                        && !file.suppressions.is_suppressed(
                            tok.line,
                            "tests/print-in-test",
                            Category::Tests,
                        )
                    {
                        diags.push(Diagnostic::new(
                            &file.path,
                            tok.line,
                            tok.col,
                            "tests/print-in-test",
                            Category::Tests,
                            sev_print,
                            format!("avoid `{}(...)` in test code", tok.text),
                        ));
                    }
                }

                if sev_unwrap != Severity::Off
                    && is_force_unwrap(toks, &sig, pos)
                    && !file.suppressions.is_suppressed(
                        tok.line,
                        "tests/force-unwrap",
                        Category::Tests,
                    )
                {
                    diags.push(Diagnostic::new(
                        &file.path,
                        tok.line,
                        tok.col,
                        "tests/force-unwrap",
                        Category::Tests,
                        sev_unwrap,
                        "avoid force-unwrap `!` in tests — prefer `try #require(...)` / `XCTUnwrap`",
                    ));
                }
            }
        }

        // Brace-tracked test body checks: empty-test & missing-assertion
        if sev_empty != Severity::Off || sev_missing_assert != Severity::Off {
            let mut brace_depth = 0usize;
            let mut saw_test_attr = false;
            let mut pending_test: Option<(String, usize)> = None;
            let mut active: Option<(String, usize, usize, String)> = None; // name, start_line, depth, body

            for (idx, code_line) in file.code_lines.iter().enumerate() {
                let line_no = idx + 1;
                let trimmed = code_line.trim();
                if trimmed.starts_with("@Test") {
                    saw_test_attr = true;
                }
                if let Some(cap) = test_func_re.captures(code_line) {
                    let name = cap[1].to_string();
                    if name.starts_with("test") || saw_test_attr {
                        pending_test = Some((name, line_no));
                    }
                    saw_test_attr = false;
                }

                if let Some((_, _, _, ref mut body)) = active {
                    body.push_str(code_line);
                    body.push('\n');
                }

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
                        if active.is_none() {
                            if let Some((name, start_line)) = pending_test.take() {
                                active = Some((name, start_line, brace_depth, String::new()));
                            }
                        }
                    } else if ch == '}' {
                        if let Some((ref name, start_line, depth, ref body)) = active {
                            if depth == brace_depth {
                                let inner = body.trim().trim_end_matches('}').trim();
                                let inner_clean = inner
                                    .lines()
                                    .filter(|l| !l.trim().is_empty())
                                    .collect::<Vec<_>>()
                                    .join("\n");

                                if inner_clean.is_empty() {
                                    if sev_empty != Severity::Off
                                        && !file.suppressions.is_suppressed(
                                            start_line,
                                            "tests/empty-test",
                                            Category::Tests,
                                        )
                                    {
                                        diags.push(Diagnostic::new(
                                            &file.path,
                                            start_line,
                                            1,
                                            "tests/empty-test",
                                            Category::Tests,
                                            sev_empty,
                                            format!("test `{}` has an empty body", name),
                                        ));
                                    }
                                } else if sev_missing_assert != Severity::Off
                                    && !default_assert_re.is_match(body)
                                    && !custom_asserts.iter().any(|r| r.is_match(body))
                                    && !file.suppressions.is_suppressed(
                                        start_line,
                                        "tests/missing-assertion",
                                        Category::Tests,
                                    )
                                {
                                    diags.push(Diagnostic::new(
                                        &file.path,
                                        start_line,
                                        1,
                                        "tests/missing-assertion",
                                        Category::Tests,
                                        sev_missing_assert,
                                        format!("test `{}` has no recognizable assertion", name),
                                    ));
                                }
                                active = None;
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
