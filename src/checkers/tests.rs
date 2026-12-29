use crate::checkers::swift::is_force_unwrap;
use crate::config::Config;
use crate::diagnostic::{Category, Diagnostic, Severity};
use crate::files::{compile_globs, file_matches_dir_or_glob};
use crate::lexer::{SwiftFile, TokenKind};
use globset::GlobSet;
use regex::{Regex, RegexSet};
use std::sync::OnceLock;

struct TestsRegexes {
    sleep: Regex,
    disabled: Regex,
    default_assert: Regex,
    test_func: Regex,
}

fn tests_regexes() -> &'static TestsRegexes {
    static RE: OnceLock<TestsRegexes> = OnceLock::new();
    RE.get_or_init(|| TestsRegexes {
        sleep: Regex::new(r"\b(?:Thread\.sleep|Task\.sleep|sleep|usleep)\s*\(").unwrap(),
        disabled: Regex::new(r"@Test\s*\([^)]*\.disabled\b|\bXCTSkip\s*\(").unwrap(),
        default_assert: Regex::new(
            r"#expect\b|#require\b|\bXCTAssert\w*\b|\bXCTFail\b|\bXCTUnwrap\b|\b(?:assert|verify|check|expect)[A-Z]\w*\s*\(",
        )
        .unwrap(),
        test_func: Regex::new(r"^\s*(?:@\w+(?:\([^)]*\))?\s+)*func\s+(test\w+|\w+)\s*\(").unwrap(),
    })
}

pub struct TestsContext<'a> {
    test_paths: &'a [String],
    globs: GlobSet,
    custom_asserts: RegexSet,
    sev_empty: Severity,
    sev_missing_assert: Severity,
    sev_sleep: Severity,
    sev_disabled: Severity,
    sev_print: Severity,
    sev_unwrap: Severity,
}

impl<'a> TestsContext<'a> {
    pub fn new(config: &'a Config) -> Option<Self> {
        if !config.is_category_enabled(Category::Tests) {
            return None;
        }
        let test_paths = config.effective_tests_paths();
        if test_paths.is_empty() {
            return None;
        }
        let valid_custom: Vec<&str> = config
            .tests
            .assertion_patterns
            .iter()
            .filter(|p| Regex::new(p).is_ok())
            .map(String::as_str)
            .collect();
        let custom_asserts = RegexSet::new(valid_custom).unwrap_or_else(|_| RegexSet::empty());

        Some(Self {
            test_paths,
            globs: compile_globs(test_paths),
            custom_asserts,
            sev_empty: config.severity_for("tests/empty-test", Category::Tests),
            sev_missing_assert: config.severity_for("tests/missing-assertion", Category::Tests),
            sev_sleep: config.severity_for("tests/sleep-in-test", Category::Tests),
            sev_disabled: config.severity_for("tests/disabled-test", Category::Tests),
            sev_print: config.severity_for("tests/print-in-test", Category::Tests),
            sev_unwrap: config.severity_for("tests/force-unwrap", Category::Tests),
        })
    }

    pub fn check_file(&self, file: &SwiftFile, diags: &mut Vec<Diagnostic>) {
        if !file_matches_dir_or_glob(&file.rel_path, self.test_paths, &self.globs) {
            return;
        }

        let regexes = tests_regexes();

        // Token checks: print / debugPrint / optional force-unwrap
        if self.sev_print != Severity::Off || self.sev_unwrap != Severity::Off {
            let toks = &file.tokens;
            let sig = &file.sig_tokens;
            let src = &file.content;

            for (pos, &ti) in sig.iter().enumerate() {
                let tok = &toks[ti];
                if self.sev_print != Severity::Off && tok.kind == TokenKind::Ident {
                    let text = tok.text(src);
                    if matches!(text, "print" | "debugPrint") {
                        let prev_is_dot = pos > 0 && toks[sig[pos - 1]].text(src) == ".";
                        let next_is_paren =
                            pos + 1 < sig.len() && toks[sig[pos + 1]].text(src) == "(";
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
                                self.sev_print,
                                format!("avoid `{}(...)` in test code", text),
                            ));
                        }
                    }
                }

                if self.sev_unwrap != Severity::Off
                    && is_force_unwrap(src, toks, sig, pos)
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
                        self.sev_unwrap,
                        "avoid force-unwrap `!` in tests — prefer `try #require(...)` / `XCTUnwrap`",
                    ));
                }
            }
        }

        // Combined single line pass: sleep, disabled, and brace-tracked test body checks
        let check_bodies =
            self.sev_empty != Severity::Off || self.sev_missing_assert != Severity::Off;
        let check_line_rules =
            self.sev_sleep != Severity::Off || self.sev_disabled != Severity::Off;
        if !check_bodies && !check_line_rules {
            return;
        }

        let mut brace_depth = 0usize;
        let mut saw_test_attr = false;
        let mut pending_test: Option<(String, usize)> = None;
        let mut active: Option<(String, usize, usize, String)> = None; // name, start_line, depth, body

        for (idx, code_line) in file.code_lines_iter().enumerate() {
            let line_no = idx + 1;

            if self.sev_sleep != Severity::Off
                && code_line.contains("sleep")
                && regexes.sleep.is_match(code_line)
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
                    self.sev_sleep,
                    "avoid sleep in tests — use deterministic waits or expectations",
                ));
            }
            if self.sev_disabled != Severity::Off
                && (code_line.contains(".disabled") || code_line.contains("XCTSkip"))
                && regexes.disabled.is_match(code_line)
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
                    self.sev_disabled,
                    "disabled or skipped test",
                ));
            }

            if !check_bodies {
                continue;
            }

            let trimmed = code_line.trim();
            if trimmed.starts_with("@Test") {
                saw_test_attr = true;
            }
            if code_line.contains("func ") {
                if let Some(cap) = regexes.test_func.captures(code_line) {
                    let name = cap[1].to_string();
                    if name.starts_with("test") || saw_test_attr {
                        pending_test = Some((name, line_no));
                    }
                    saw_test_attr = false;
                }
            }

            if let Some((_, _, _, ref mut body)) = active {
                body.push_str(code_line);
                body.push('\n');
            }

            if code_line.contains('{') || code_line.contains('}') {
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
                                let has_content = inner.lines().any(|l| !l.trim().is_empty());

                                if !has_content {
                                    if self.sev_empty != Severity::Off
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
                                            self.sev_empty,
                                            format!("test `{}` has an empty body", name),
                                        ));
                                    }
                                } else if self.sev_missing_assert != Severity::Off
                                    && !regexes.default_assert.is_match(body)
                                    && !self.custom_asserts.is_match(body)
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
                                        self.sev_missing_assert,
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
}

pub fn check(config: &Config, files: &[&SwiftFile]) -> Vec<Diagnostic> {
    let Some(ctx) = TestsContext::new(config) else {
        return Vec::new();
    };
    let mut diags = Vec::new();
    for file in files {
        ctx.check_file(file, &mut diags);
    }
    diags
}
