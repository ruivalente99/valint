use std::path::PathBuf;
use valint::lexer::{lex_swift, SwiftFile, TokenKind};

/// Deterministic xorshift64 PRNG (zero external dependencies).
struct XorShift64 {
    state: u64,
}

impl XorShift64 {
    fn new(seed: u64) -> Self {
        assert_ne!(seed, 0, "xorshift64 seed must be non-zero");
        Self { state: seed }
    }

    fn next_u64(&mut self) -> u64 {
        let mut x = self.state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.state = x;
        x
    }

    fn next_usize(&mut self, upper: usize) -> usize {
        if upper == 0 {
            0
        } else {
            (self.next_u64() as usize) % upper
        }
    }

    fn choose<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.next_usize(items.len())]
    }

    fn gen_bool(&mut self, num: u64, den: u64) -> bool {
        (self.next_u64() % den) < num
    }
}

fn to_usize<T>(v: T) -> usize
where
    T: TryInto<usize>,
    T::Error: std::fmt::Debug,
{
    v.try_into().unwrap()
}

fn assert_token_invariants(src: &str, context: &str) {
    let tokens = lex_swift(src);
    let len = src.len();
    let mut prev_pos: Option<(usize, usize)> = None;

    for (idx, tok) in tokens.iter().enumerate() {
        let start = to_usize(tok.start);
        let end = to_usize(tok.end);
        let line = to_usize(tok.line);
        let col = to_usize(tok.col);

        assert!(
            start <= end && end <= len,
            "[{context}] token #{idx} ({:?}) out of bounds: {start}..{end} (src.len() == {len})",
            tok.kind
        );
        assert!(
            src.is_char_boundary(start) && src.is_char_boundary(end),
            "[{context}] token #{idx} ({:?}) not on UTF-8 char boundary: {start}..{end}",
            tok.kind
        );
        // Must slice cleanly without panicking.
        let _slice = &src[start..end];

        assert!(
            line >= 1 && col >= 1,
            "[{context}] token #{idx} ({:?}) has invalid position {line}:{col}",
            tok.kind
        );
        if let Some((prev_line, prev_col)) = prev_pos {
            assert!(
                (prev_line, prev_col) <= (line, col),
                "[{context}] non-monotonic position at token #{idx}: {prev_line}:{prev_col} > {line}:{col}"
            );
        }
        prev_pos = Some((line, col));
    }

    // Also verify full SwiftFile construction and suppression parsing never panic.
    let aliases = ["design-ignore".to_string()];
    let forbidden = ["i18n-ignore".to_string()];
    let file = SwiftFile::from_source(
        PathBuf::from("fuzz.swift"),
        "fuzz.swift".to_string(),
        src.to_string(),
        &aliases,
        &forbidden,
    );
    assert_eq!(file.content, src);
    assert_eq!(file.tokens.len(), tokens.len());
    let _ = file.line_count();
}

const UNICODE_SAMPLES: &[&str] = &[
    "café",
    "ação",
    "não",
    "coração",
    "日本語",
    "中文测试",
    "한국어",
    "🚀",
    "👩‍💻",
    "🇺🇸",
    "e\u{0301}",
    "a\u{0308}\u{0323}",
    "\u{200B}",
    "\u{FEFF}",
    "λ",
    "π",
    "Ω",
];

const ATOMS: &[&str] = &[
    // Identifiers & keywords
    "let",
    "var",
    "func",
    "return",
    "throw",
    "try",
    "await",
    "if",
    "guard",
    "while",
    "case",
    "in",
    "where",
    "else",
    "do",
    "`default`",
    "`class`",
    "`unclosed",
    "$0",
    "_value",
    "camelCase",
    "Text",
    // Multibyte UTF-8
    "café",
    "ação",
    "日本語",
    "🚀",
    "👩‍💻",
    "e\u{0301}",
    // Operators & punctuation
    "(",
    ")",
    "{",
    "}",
    "[",
    "]",
    ",",
    ";",
    ":",
    "=",
    "==",
    "??",
    "->",
    "+",
    "-",
    "*",
    "/",
    "\\",
    "#",
    "##",
    "###",
    "\"",
    "\"\"\"",
    "\n",
    "\r\n",
    " ",
    "\t",
    // Comments (balanced, nested, unterminated, suppressions)
    "// comment\n",
    "// valint-ignore: all\n",
    "// valint-disable-next-line design/raw-spacing\n",
    "// valint-disable swift\n",
    "// design-ignore: ok\n",
    "// i18n-ignore: forbidden\n",
    "// café 日本語 🚀\n",
    "/* simple */",
    "/* a /* b /* c */ b */ a */",
    "/* unterminated /* nested",
    "/* café */",
    "/*/",
    "/*/*/",
    // Strings (standard, raw, multiline, raw multiline, unterminated, escapes)
    "\"\"",
    "\"hello\"",
    "\"café ação 日本語 🚀\"",
    "\"escaped \\\"quote\\\" \\n \\t \\\\\"",
    "\"unterminated",
    "#\"raw \"quote\" \\n no interp\"#",
    "##\"raw ##\"nested\"## \\#(x)\"##",
    "###\"raw\"###",
    "#\"unterminated raw",
    "\"\"\"\nmultiline\nline 2 café 🚀\n\"\"\"",
    "#\"\"\"\nraw multiline \"\"\" inside\n\"\"\"#",
    "\"\"\"unterminated multiline",
    "\"\\(x)\"",
    "\"\\(a + \"\\(b ?? \"\")\")\"",
    "\"\\(a + \"\\(b + \"\\(c)\")\")\"",
    "\"\\(foo(\"",
    "\"\\(foo(bar: [1, 2], baz: \"inner\"",
    "#\"raw \\#(a ?? \"\") end\"#",
    "##\"raw2 \\##(a + 1) end\"##",
    "\"\\",
    "\"\\\\",
    "\"\\u{1F680}\"",
    // Regex literals & division & extended regex
    "/[a-z]+/",
    "/\"[^\"]*\"|\\/\\/.*/",
    "/café|日本語|🚀/",
    "/unclosed",
    "/a[b/]c/",
    "a / b / c",
    "let x = a / b\n",
    "#/[a-z]+/#",
    "##/foo #/ bar/##",
    "#/unterminated",
    // Numeric literals (valid & malformed)
    "0",
    "42",
    "1_000_000",
    "3.14159",
    "0xDEAD_BEEF",
    "0Xcafe",
    "0b1010_0101",
    "0B11",
    "0o755",
    "0O77",
    "1e-5",
    "2.5E+10",
    "0x",
    "0b",
    "0o",
    "1_",
    "1e",
    "1e+",
    "1e-",
    "0x_DEAD_BEEF_",
    "123.456.789",
];

const SWIFTUI_SNIPPETS: &[&str] = &[
    r###"import SwiftUI

// valint-disable-next-line swift/any-view
struct ProfileCard: View {
    let name: String = "João Conceição 🚀"
    let bio: String = """
    Olá, mundo! 日本語テスト
    Score: \(compute(label: "nível \(1_000)") ?? "")
    """
    let pattern = /^[a-zA-Zçãõé]+$/
    let extended = #/\d{1,3}(?:_\d{3})*/#
    let raw = ##"Escape \#(name) and \##(name) and "quotes""##
    /* outer /* middle /* inner café */ middle */ outer */
    var body: some View {
        let ratio = (10 + 20) / 3 / 2
        VStack(spacing: 16) {
            Text(name)
            Text("Total: \(ratio + 0xDEAD_BEEF)")
        }
        .padding(12)
        .accessibilityLabel("Perfil de \(name)")
    }
}
"###,
    r##"import Foundation

enum MathHelper {
    static let hex = 0xFF_00_AA
    static let bin = 0b1010_1100
    static let oct = 0o755
    static let sci = 1.25e-5
    static let regex = /"[^"]*"|\/\/.*|[a-z]+\/[0-9]+/
    static func greet(_ user: String?) -> String {
        let safe = user ?? "padrão 👩‍💻"
        return "Olá \(safe.replacing(/[\s]+/, with: " ")) (\(safe.count))"
    }
}
"##,
    r##"struct RawDemo: View {
    let multi = #"""
    Linha 1 com "aspas" e """três"""
    Interpolação literal: \(nãoInterpola)
    Interpolação real: \#(1 + 2 * 3)
    """#
    let weird = "\((a ?? "x") + (b ?? "\(c ?? "中文")"))"
    var body: some View {
        Text(multi + weird) // valint-ignore: strings
    }
}
"##,
];

#[test]
fn fuzz_random_token_soups() {
    let mut rng = XorShift64::new(0x5A17_C0DE_CAFE_BABE);
    const ITERATIONS: usize = 3_000;

    for iter in 0..ITERATIONS {
        let parts = 1 + rng.next_usize(32);
        let mut src = String::with_capacity(parts * 12);
        for _ in 0..parts {
            if rng.gen_bool(1, 10) {
                src.push_str(rng.choose(UNICODE_SAMPLES));
            } else {
                src.push_str(rng.choose(ATOMS));
            }
            if rng.gen_bool(1, 4) {
                src.push(' ');
            }
        }
        assert_token_invariants(&src, &format!("soup #{iter}"));
    }
}

#[test]
fn fuzz_deeply_nested_constructs() {
    let mut rng = XorShift64::new(0xDEAD_BEEF_1234_5678);

    // Deeply nested block comments (balanced and unterminated).
    for depth in [1, 5, 25, 100, 250] {
        let mut s = String::new();
        for _ in 0..depth {
            s.push_str("/* café ");
        }
        s.push('🚀');
        for _ in 0..depth {
            s.push_str(" */");
        }
        assert_token_invariants(&s, &format!("nested-comment-balanced-{depth}"));

        let unterminated = "/* ".repeat(depth) + "日本語";
        assert_token_invariants(&unterminated, &format!("nested-comment-open-{depth}"));
    }

    // Deeply nested string interpolations (balanced and malformed/unclosed).
    for depth in [1, 5, 20, 60] {
        let mut balanced = String::new();
        for i in 0..depth {
            balanced.push_str(&format!("\"lvl{i} \\(a + "));
        }
        balanced.push_str("\"leaf café\"");
        for _ in 0..depth {
            balanced.push_str(")\"");
        }
        assert_token_invariants(&balanced, &format!("nested-interp-balanced-{depth}"));

        let mut broken = String::new();
        for _ in 0..depth {
            broken.push_str("\"\\(foo(");
        }
        assert_token_invariants(&broken, &format!("nested-interp-open-{depth}"));
    }

    // Raw strings with varying hash counts and mismatched closers.
    for hashes in 0..=8 {
        let h = "#".repeat(hashes);
        let h_less = "#".repeat(hashes.saturating_sub(1));
        let src = format!("let s = {h}\"hello {h_less}\" café \\{h}(x ?? \"\") 🚀\"{h}");
        assert_token_invariants(&src, &format!("raw-string-{hashes}"));

        let multi = format!("let m = {h}\"\"\"\nline 1\n\"\"\"{h_less}\nline 2\n\"\"\"{h}");
        assert_token_invariants(&multi, &format!("raw-multiline-{hashes}"));
    }

    // Random mutations of nested templates.
    let templates = [
        "\"\\(a + \"\\(b ?? \"\")\")\"",
        "#\"\\#(foo(bar: \"baz\"))\"#",
        "/* /* /* café */ */ */",
        "let r = /[a-z]+/ + a / b / c",
        "let e = #/\\d+/#",
        "let n = 0xDEAD_BEEF + 0b1010 + 0o77 + 1e-5 + 0x + 1_",
    ];
    for iter in 0..500 {
        let base = *rng.choose(&templates);
        let chars: Vec<char> = base.chars().collect();
        let mut out = String::new();
        for ch in chars {
            match rng.next_usize(10) {
                0 => out.push_str(rng.choose(UNICODE_SAMPLES)),
                1 => {} // drop char
                2 => {
                    out.push(ch);
                    out.push(ch);
                }
                _ => out.push(ch),
            }
        }
        assert_token_invariants(&out, &format!("template-mut #{iter}"));
    }
}

#[test]
fn fuzz_swiftui_snippet_all_utf8_prefixes_and_slices() {
    for (s_idx, snippet) in SWIFTUI_SNIPPETS.iter().enumerate() {
        let boundaries: Vec<usize> = snippet
            .char_indices()
            .map(|(i, _)| i)
            .chain(std::iter::once(snippet.len()))
            .collect();

        // Every prefix boundary simulates typing mid-edit.
        for &end in &boundaries {
            assert_token_invariants(&snippet[..end], &format!("snippet-{s_idx}-prefix-{end}"));
        }

        // Random interior slices across valid UTF-8 boundaries.
        let mut rng = XorShift64::new(0x1337_0001 + s_idx as u64);
        for iter in 0..400 {
            let a = rng.next_usize(boundaries.len());
            let b = rng.next_usize(boundaries.len());
            let (start, end) = if a <= b {
                (boundaries[a], boundaries[b])
            } else {
                (boundaries[b], boundaries[a])
            };
            assert_token_invariants(
                &snippet[start..end],
                &format!("snippet-{s_idx}-slice-{iter}-{start}..{end}"),
            );
        }
    }
}

#[test]
fn fuzz_targeted_unicode_escape_and_regex_edges() {
    let cases = [
        // Valid & tricky unicode escapes / multibyte characters after backslashes.
        ("escape-accent-str", "let s = \"\\é\""),
        ("escape-emoji-str", "let s = \"\\🚀\""),
        ("escape-cjk-str", "let s = \"\\日本語\""),
        ("escape-raw-accent", "let s = #\"\\#é\"#"),
        ("escape-accent-regex", "let r = /\\é/"),
        ("escape-cjk-regex", "let r = /\\日本語/"),
        ("escape-eof-str", "\""),
        ("escape-eof-backslash", "\"\\"),
        ("escape-eof-regex", "let r = /\\"),
        ("division-chain", "let x = a / b / c / d"),
        ("extended-regex", "let r = #/[a-zçã]+/#"),
        (
            "malformed-numbers",
            "let a = 0x; let b = 0b; let c = 0o; let d = 1_; let e = 1e-",
        ),
    ];

    for (name, src) in cases {
        assert_token_invariants(src, name);
    }

    // Sanity check: basic regex vs division vs numeric literals still classify properly.
    let regex_src = "let r = /[a-z]+/\nlet d = a / b / c\nlet n = 0xDEAD_BEEF\n";
    let tokens = lex_swift(regex_src);
    assert!(tokens.iter().any(|t| t.kind == TokenKind::RegexLiteral));
    assert!(tokens.iter().any(|t| {
        t.kind == TokenKind::Number
            && &regex_src[to_usize(t.start)..to_usize(t.end)] == "0xDEAD_BEEF"
    }));
}
