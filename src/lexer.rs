use crate::diagnostic::Category;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Ident,
    Number,
    StringSegment,
    StringInterpStart,
    StringInterpEnd,
    LineComment,
    BlockComment,
    RegexLiteral,
    Punct,
    Newline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Token {
    pub kind: TokenKind,
    pub line: usize, // 1-indexed
    pub col: usize,  // 1-indexed
    pub start: usize,
    pub end: usize,
}

impl Token {
    #[inline]
    pub fn text<'a>(&self, src: &'a str) -> &'a str {
        &src[self.start..self.end]
    }
}

#[derive(Debug, Clone)]
pub struct ForbiddenMarker {
    pub line: usize,
    pub col: usize,
    pub marker: String,
}

#[derive(Debug, Clone, Default)]
pub struct Suppressions {
    file_disabled: HashSet<String>,
    line_disabled: HashMap<usize, HashSet<String>>,
    alias_lines: HashMap<usize, Vec<String>>,
    pub forbidden_markers: Vec<ForbiddenMarker>,
}

impl Suppressions {
    #[inline]
    pub fn is_suppressed(&self, line: usize, rule_id: &str, category: Category) -> bool {
        if self.file_disabled.is_empty()
            && self.line_disabled.is_empty()
            && self.alias_lines.is_empty()
        {
            return false;
        }
        let cat = category.as_str();
        if !self.file_disabled.is_empty() && self.matches_set(&self.file_disabled, rule_id, cat) {
            return true;
        }
        if let Some(set) = self.line_disabled.get(&line) {
            if self.matches_set(set, rule_id, cat) {
                return true;
            }
        }
        if let Some(aliases) = self.alias_lines.get(&line) {
            for alias_lower in aliases {
                if alias_lower.starts_with(cat) {
                    return true;
                }
            }
        }
        false
    }

    fn matches_set(&self, set: &HashSet<String>, rule_id: &str, cat: &str) -> bool {
        set.contains("all") || set.contains(rule_id) || set.contains(cat)
    }

    fn parse_targets(raw: &str) -> Vec<String> {
        let body = raw.split('—').next().unwrap_or(raw);
        let body = body.split("--").next().unwrap_or(body);
        body.split(|c: char| c == ',' || c.is_whitespace())
            .map(|s| s.trim().trim_end_matches(':').to_ascii_lowercase())
            .filter(|s| !s.is_empty())
            .collect()
    }

    pub fn from_tokens(
        src: &str,
        tokens: &[Token],
        ignore_aliases: &[String],
        forbidden_ignores: &[String],
    ) -> Self {
        let mut sup = Suppressions::default();

        for tok in tokens {
            if !matches!(tok.kind, TokenKind::LineComment | TokenKind::BlockComment) {
                continue;
            }
            let text = tok.text(src);
            let line = tok.line;
            let col = tok.col;

            for marker in forbidden_ignores {
                if text.contains(marker) {
                    sup.forbidden_markers.push(ForbiddenMarker {
                        line,
                        col,
                        marker: marker.clone(),
                    });
                }
            }

            if let Some(idx) = text.find("valint-disable-next-line") {
                let after = text[idx + "valint-disable-next-line".len()..].trim_start_matches(':');
                let targets = Self::parse_targets(after);
                let entry = sup.line_disabled.entry(line + 1).or_default();
                if targets.is_empty() {
                    entry.insert("all".to_string());
                } else {
                    entry.extend(targets);
                }
            } else if let Some(idx) = text.find("valint-ignore") {
                let after = text[idx + "valint-ignore".len()..].trim_start_matches(':');
                let targets = Self::parse_targets(after);
                let entry = sup.line_disabled.entry(line).or_default();
                if targets.is_empty() {
                    entry.insert("all".to_string());
                } else {
                    entry.extend(targets);
                }
            } else if let Some(idx) = text.find("valint-disable") {
                let after = text[idx + "valint-disable".len()..].trim_start_matches(':');
                let targets = Self::parse_targets(after);
                if targets.is_empty() {
                    sup.file_disabled.insert("all".to_string());
                } else {
                    sup.file_disabled.extend(targets);
                }
            }

            for alias in ignore_aliases {
                if text.contains(alias) {
                    sup.alias_lines
                        .entry(line)
                        .or_default()
                        .push(alias.to_ascii_lowercase());
                }
            }
        }

        sup
    }
}

#[derive(Debug, Clone)]
pub struct SwiftFile {
    pub path: PathBuf,
    pub rel_path: String,
    pub file_name: String,
    pub content: String,
    pub code: String,
    pub line_starts: Vec<usize>,
    pub tokens: Vec<Token>,
    pub sig_tokens: Vec<usize>,
    pub suppressions: Suppressions,
}

#[inline]
pub(crate) fn slice_line_at<'a>(buf: &'a str, line_starts: &[usize], idx: usize) -> &'a str {
    let start = line_starts[idx];
    let end = line_starts.get(idx + 1).copied().unwrap_or(buf.len());
    let s = &buf[start..end];
    let s = s.strip_suffix('\n').unwrap_or(s);
    s.strip_suffix('\r').unwrap_or(s)
}

impl SwiftFile {
    pub fn from_source(
        path: PathBuf,
        rel_path: String,
        content: String,
        ignore_aliases: &[String],
        forbidden_ignores: &[String],
    ) -> Self {
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let tokens = lex_swift(&content);
        let line_starts = build_line_starts(&content);
        let code = build_code(&content, &tokens);
        let sig_tokens: Vec<usize> = tokens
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
        let suppressions =
            Suppressions::from_tokens(&content, &tokens, ignore_aliases, forbidden_ignores);
        Self {
            path,
            rel_path,
            file_name,
            content,
            code,
            line_starts,
            tokens,
            sig_tokens,
            suppressions,
        }
    }

    pub fn load(
        path: &Path,
        root: &Path,
        ignore_aliases: &[String],
        forbidden_ignores: &[String],
    ) -> std::io::Result<Self> {
        let content = std::fs::read_to_string(path)?;
        let rel_path = path
            .strip_prefix(root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        Ok(Self::from_source(
            path.to_path_buf(),
            rel_path,
            content,
            ignore_aliases,
            forbidden_ignores,
        ))
    }

    #[inline]
    pub fn line_count(&self) -> usize {
        self.line_starts.len()
    }

    #[inline]
    pub fn line(&self, idx: usize) -> &str {
        if idx < self.line_starts.len() {
            slice_line_at(&self.content, &self.line_starts, idx)
        } else {
            ""
        }
    }

    #[inline]
    pub fn code_line(&self, idx: usize) -> &str {
        if idx < self.line_starts.len() {
            slice_line_at(&self.code, &self.line_starts, idx)
        } else {
            ""
        }
    }

    pub fn lines_iter(&self) -> impl Iterator<Item = &str> {
        (0..self.line_starts.len()).map(|i| slice_line_at(&self.content, &self.line_starts, i))
    }

    pub fn code_lines_iter(&self) -> impl Iterator<Item = &str> {
        (0..self.line_starts.len()).map(|i| slice_line_at(&self.code, &self.line_starts, i))
    }

    #[inline]
    pub fn token_text(&self, tok: &Token) -> &str {
        tok.text(&self.content)
    }
}

fn build_line_starts(src: &str) -> Vec<usize> {
    if src.is_empty() {
        return Vec::new();
    }
    let bytes = src.as_bytes();
    let mut starts = Vec::with_capacity(bytes.len() / 32 + 1);
    starts.push(0);
    for (i, &b) in bytes.iter().enumerate() {
        if b == b'\n' && i + 1 < bytes.len() {
            starts.push(i + 1);
        }
    }
    starts
}

fn build_code(src: &str, tokens: &[Token]) -> String {
    let mut masked = src.as_bytes().to_vec();
    for tok in tokens {
        if matches!(tok.kind, TokenKind::LineComment | TokenKind::BlockComment) {
            for b in &mut masked[tok.start..tok.end] {
                if *b != b'\n' && *b != b'\r' {
                    *b = b' ';
                }
            }
        }
    }
    String::from_utf8(masked).expect("ASCII space masking preserves valid UTF-8")
}

#[inline]
fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'$'
}

#[inline]
fn is_ident_cont(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

fn is_regex_start(src: &[u8], i: usize) -> bool {
    if i + 1 >= src.len() {
        return false;
    }
    let nxt = src[i + 1];
    if matches!(nxt, b'/' | b'*' | b'\n' | b'\r' | b' ' | b'\t') {
        return false;
    }
    let mut j = i;
    while j > 0 && matches!(src[j - 1], b' ' | b'\t') {
        j -= 1;
    }
    if j == 0 {
        return true;
    }
    let prev = src[j - 1];
    if matches!(
        prev,
        b'(' | b'['
            | b'{'
            | b','
            | b';'
            | b':'
            | b'='
            | b'!'
            | b'?'
            | b'&'
            | b'|'
            | b'^'
            | b'~'
            | b'+'
            | b'-'
            | b'*'
            | b'<'
            | b'>'
            | b'\n'
    ) {
        return true;
    }
    let mut k = j;
    while k > 0 && is_ident_cont(src[k - 1]) {
        k -= 1;
    }
    if k == j {
        return false;
    }
    matches!(
        &src[k..j],
        b"return"
            | b"throw"
            | b"try"
            | b"await"
            | b"case"
            | b"in"
            | b"where"
            | b"if"
            | b"while"
            | b"guard"
            | b"let"
            | b"var"
            | b"else"
            | b"do"
    )
}

#[derive(Debug, Clone, Copy)]
struct InterpFrame {
    paren_depth: usize,
    hashes: usize,
    multiline: bool,
}

pub fn lex_swift(src: &str) -> Vec<Token> {
    let bytes = src.as_bytes();
    let n = bytes.len();
    let mut tokens = Vec::with_capacity(n / 8 + 16);
    let mut i = 0usize;
    let mut line = 1usize;
    let mut col = 1usize;
    let mut interp_stack: Vec<InterpFrame> = Vec::new();

    let scan_string_body = |i: &mut usize,
                            line: &mut usize,
                            col: &mut usize,
                            tokens: &mut Vec<Token>,
                            interp_stack: &mut Vec<InterpFrame>,
                            hashes: usize,
                            multiline: bool| {
        let start = *i;
        let start_line = *line;
        let start_col = *col;
        let close_quotes: &[u8] = if multiline { b"\"\"\"" } else { b"\"" };

        while *i < n {
            let b = bytes[*i];
            if b == b'\\' {
                let mut h = 0usize;
                while *i + 1 + h < n && bytes[*i + 1 + h] == b'#' {
                    h += 1;
                }
                if h == hashes && *i + 1 + h < n && bytes[*i + 1 + h] == b'(' {
                    if *i > start || start_col > 0 {
                        tokens.push(Token {
                            kind: TokenKind::StringSegment,
                            line: start_line,
                            col: start_col,
                            start,
                            end: *i,
                        });
                    }
                    let interp_start = *i;
                    let interp_line = *line;
                    let interp_col = *col;
                    let len = 2 + h;
                    *i += len;
                    *col += len;
                    tokens.push(Token {
                        kind: TokenKind::StringInterpStart,
                        line: interp_line,
                        col: interp_col,
                        start: interp_start,
                        end: *i,
                    });
                    interp_stack.push(InterpFrame {
                        paren_depth: 1,
                        hashes,
                        multiline,
                    });
                    return;
                }
                if h == hashes && *i + 1 + h < n {
                    let next_pos = *i + 1 + h;
                    let next = bytes[next_pos];
                    if next == b'\n' {
                        *i = next_pos + 1;
                        *line += 1;
                        *col = 1;
                    } else if next < 0x80 {
                        *i = next_pos + 1;
                        *col += 2 + h;
                    } else {
                        let ch_len = src[next_pos..]
                            .chars()
                            .next()
                            .map(|c| c.len_utf8())
                            .unwrap_or(1);
                        *i = next_pos + ch_len;
                        *col += 2 + h;
                    }
                    continue;
                }
                *i += 1;
                *col += 1;
                continue;
            }

            if b == b'"' && bytes[*i..].starts_with(close_quotes) {
                let after = *i + close_quotes.len();
                let mut ok = true;
                for off in 0..hashes {
                    if after + off >= n || bytes[after + off] != b'#' {
                        ok = false;
                        break;
                    }
                }
                if ok {
                    tokens.push(Token {
                        kind: TokenKind::StringSegment,
                        line: start_line,
                        col: start_col,
                        start,
                        end: *i,
                    });
                    let step = close_quotes.len() + hashes;
                    *i += step;
                    *col += step;
                    return;
                }
            }

            if b == b'\n' {
                *i += 1;
                *line += 1;
                *col = 1;
            } else if b < 0x80 {
                *i += 1;
                *col += 1;
            } else {
                let ch_len = src[*i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                *i += ch_len;
                *col += 1;
            }
        }

        tokens.push(Token {
            kind: TokenKind::StringSegment,
            line: start_line,
            col: start_col,
            start,
            end: *i,
        });
    };

    while i < n {
        let b = bytes[i];

        if let Some(frame) = interp_stack.last_mut() {
            if b == b'(' {
                frame.paren_depth += 1;
                tokens.push(Token {
                    kind: TokenKind::Punct,
                    line,
                    col,
                    start: i,
                    end: i + 1,
                });
                i += 1;
                col += 1;
                continue;
            }
            if b == b')' {
                if frame.paren_depth == 1 {
                    let frame = interp_stack.pop().unwrap();
                    tokens.push(Token {
                        kind: TokenKind::StringInterpEnd,
                        line,
                        col,
                        start: i,
                        end: i + 1,
                    });
                    i += 1;
                    col += 1;
                    scan_string_body(
                        &mut i,
                        &mut line,
                        &mut col,
                        &mut tokens,
                        &mut interp_stack,
                        frame.hashes,
                        frame.multiline,
                    );
                    continue;
                }
                frame.paren_depth -= 1;
                tokens.push(Token {
                    kind: TokenKind::Punct,
                    line,
                    col,
                    start: i,
                    end: i + 1,
                });
                i += 1;
                col += 1;
                continue;
            }
        }

        if b == b'\n' {
            tokens.push(Token {
                kind: TokenKind::Newline,
                line,
                col,
                start: i,
                end: i + 1,
            });
            i += 1;
            line += 1;
            col = 1;
            continue;
        }

        if matches!(b, b' ' | b'\t' | b'\r') {
            i += 1;
            col += 1;
            continue;
        }

        // Raw string #"..."# or #"""..."""#
        if b == b'#' {
            let mut j = i;
            while j < n && bytes[j] == b'#' {
                j += 1;
            }
            if j < n && bytes[j] == b'"' {
                let hashes = j - i;
                let multiline = bytes[j..].starts_with(b"\"\"\"");
                let delim_len = if multiline { 3 } else { 1 };
                i = j + delim_len;
                col += hashes + delim_len;
                scan_string_body(
                    &mut i,
                    &mut line,
                    &mut col,
                    &mut tokens,
                    &mut interp_stack,
                    hashes,
                    multiline,
                );
                continue;
            }
        }

        // String literal "..." or """..."""
        if b == b'"' {
            let multiline = bytes[i..].starts_with(b"\"\"\"");
            let delim_len = if multiline { 3 } else { 1 };
            i += delim_len;
            col += delim_len;
            scan_string_body(
                &mut i,
                &mut line,
                &mut col,
                &mut tokens,
                &mut interp_stack,
                0,
                multiline,
            );
            continue;
        }

        // Line comment //
        if b == b'/' && i + 1 < n && bytes[i + 1] == b'/' {
            let start = i;
            let start_line = line;
            let start_col = col;
            i += 2;
            col += 2;
            while i < n && bytes[i] != b'\n' {
                if bytes[i] < 0x80 {
                    i += 1;
                } else {
                    let ch_len = src[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                    i += ch_len;
                }
                col += 1;
            }
            tokens.push(Token {
                kind: TokenKind::LineComment,
                line: start_line,
                col: start_col,
                start,
                end: i,
            });
            continue;
        }

        // Nested block comment /* /* */ */
        if b == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
            let start = i;
            let start_line = line;
            let start_col = col;
            let mut depth = 1usize;
            i += 2;
            col += 2;
            while i < n && depth > 0 {
                if bytes[i] == b'/' && i + 1 < n && bytes[i + 1] == b'*' {
                    depth += 1;
                    i += 2;
                    col += 2;
                } else if bytes[i] == b'*' && i + 1 < n && bytes[i + 1] == b'/' {
                    depth -= 1;
                    i += 2;
                    col += 2;
                } else if bytes[i] == b'\n' {
                    i += 1;
                    line += 1;
                    col = 1;
                } else if bytes[i] < 0x80 {
                    i += 1;
                    col += 1;
                } else {
                    let ch_len = src[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                    i += ch_len;
                    col += 1;
                }
            }
            tokens.push(Token {
                kind: TokenKind::BlockComment,
                line: start_line,
                col: start_col,
                start,
                end: i,
            });
            continue;
        }

        // Regex literal /.../
        if b == b'/' && is_regex_start(bytes, i) {
            let start = i;
            let start_line = line;
            let start_col = col;
            let mut j = i + 1;
            let mut in_class = false;
            let mut found = false;
            while j < n && bytes[j] != b'\n' {
                if bytes[j] == b'\\' {
                    j += 1;
                    if j < n && bytes[j] != b'\n' {
                        let ch_len = if bytes[j] < 0x80 {
                            1
                        } else {
                            src[j..].chars().next().map(|c| c.len_utf8()).unwrap_or(1)
                        };
                        j += ch_len;
                    }
                    continue;
                }
                if bytes[j] == b'[' {
                    in_class = true;
                } else if bytes[j] == b']' {
                    in_class = false;
                } else if bytes[j] == b'/' && !in_class {
                    j += 1;
                    found = true;
                    break;
                }
                if bytes[j] < 0x80 {
                    j += 1;
                } else {
                    let ch_len = src[j..].chars().next().map(|c| c.len_utf8()).unwrap_or(1);
                    j += ch_len;
                }
            }
            if found {
                let chars = src[start..j].chars().count();
                tokens.push(Token {
                    kind: TokenKind::RegexLiteral,
                    line: start_line,
                    col: start_col,
                    start,
                    end: j,
                });
                i = j;
                col += chars;
                continue;
            }
        }

        // Numeric literal
        if b.is_ascii_digit() {
            let start = i;
            let start_line = line;
            let start_col = col;
            if b == b'0'
                && i + 1 < n
                && matches!(bytes[i + 1], b'x' | b'X' | b'b' | b'B' | b'o' | b'O')
            {
                i += 2;
                col += 2;
                while i < n && (bytes[i].is_ascii_hexdigit() || bytes[i] == b'_') {
                    i += 1;
                    col += 1;
                }
            } else {
                while i < n && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                    i += 1;
                    col += 1;
                }
                if i + 1 < n && bytes[i] == b'.' && bytes[i + 1].is_ascii_digit() {
                    i += 1;
                    col += 1;
                    while i < n && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                        i += 1;
                        col += 1;
                    }
                }
                if i < n && matches!(bytes[i], b'e' | b'E') {
                    let mut j = i + 1;
                    if j < n && matches!(bytes[j], b'+' | b'-') {
                        j += 1;
                    }
                    if j < n && bytes[j].is_ascii_digit() {
                        col += j - i;
                        i = j;
                        while i < n && (bytes[i].is_ascii_digit() || bytes[i] == b'_') {
                            i += 1;
                            col += 1;
                        }
                    }
                }
            }
            tokens.push(Token {
                kind: TokenKind::Number,
                line: start_line,
                col: start_col,
                start,
                end: i,
            });
            continue;
        }

        // Backtick-escaped identifier `default`
        if b == b'`' {
            let start = i;
            let start_line = line;
            let start_col = col;
            let mut j = i + 1;
            while j < n && bytes[j] != b'`' && bytes[j] != b'\n' {
                j += 1;
            }
            if j < n && bytes[j] == b'`' {
                j += 1;
                let chars = src[start..j].chars().count();
                tokens.push(Token {
                    kind: TokenKind::Ident,
                    line: start_line,
                    col: start_col,
                    start,
                    end: j,
                });
                i = j;
                col += chars;
                continue;
            }
        }

        // Identifier
        if is_ident_start(b) {
            let start = i;
            let start_line = line;
            let start_col = col;
            i += 1;
            col += 1;
            while i < n && is_ident_cont(bytes[i]) {
                i += 1;
                col += 1;
            }
            tokens.push(Token {
                kind: TokenKind::Ident,
                line: start_line,
                col: start_col,
                start,
                end: i,
            });
            continue;
        }

        // Punctuation / operator (single UTF-8 char)
        let ch_len = if b < 0x80 {
            1
        } else {
            src[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1)
        };
        tokens.push(Token {
            kind: TokenKind::Punct,
            line,
            col,
            start: i,
            end: i + ch_len,
        });
        i += ch_len;
        col += 1;
    }

    tokens
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lexes_urls_regex_and_nested_block_comments() {
        let src = "let u = \"https://a/b\"\nlet r = s.replacing(/\"[^\"]*\"|\\/\\/.*/, with: \"\")\n/* a /* b */ c */\n// note\n";
        let toks = lex_swift(src);
        let comments: Vec<&str> = toks
            .iter()
            .filter(|t| matches!(t.kind, TokenKind::LineComment | TokenKind::BlockComment))
            .map(|t| t.text(src))
            .collect();
        assert_eq!(comments, vec!["/* a /* b */ c */", "// note"]);
        let regexes: Vec<&str> = toks
            .iter()
            .filter(|t| t.kind == TokenKind::RegexLiteral)
            .map(|t| t.text(src))
            .collect();
        assert_eq!(regexes, vec!["/\"[^\"]*\"|\\/\\/.*/"]);
    }

    #[test]
    fn lexes_nested_string_interpolation() {
        let src = r#"let s = "hello \(foo(a: "nested \(1)")) world""#;
        let toks = lex_swift(src);
        let nums: Vec<&str> = toks
            .iter()
            .filter(|t| t.kind == TokenKind::Number)
            .map(|t| t.text(src))
            .collect();
        assert_eq!(nums, vec!["1"]);
        let segs: Vec<&str> = toks
            .iter()
            .filter(|t| t.kind == TokenKind::StringSegment)
            .map(|t| t.text(src))
            .collect();
        assert!(segs.contains(&"hello "));
        assert!(segs.contains(&"nested "));
        assert!(segs.contains(&" world"));
    }

    #[test]
    fn parses_suppressions_and_aliases() {
        let src = "// valint-disable-next-line swift/any-view\nAnyView(Text(\"x\"))\nlet x = 1 // design-ignore: custom\n// i18n-ignore: nope\n";
        let file = SwiftFile::from_source(
            PathBuf::from("a.swift"),
            "a.swift".to_string(),
            src.to_string(),
            &["design-ignore".to_string()],
            &["i18n-ignore".to_string()],
        );
        assert!(file
            .suppressions
            .is_suppressed(2, "swift/any-view", Category::Swift));
        assert!(file
            .suppressions
            .is_suppressed(3, "design/raw-spacing", Category::Design));
        assert!(!file
            .suppressions
            .is_suppressed(3, "swift/any-view", Category::Swift));
        assert_eq!(file.suppressions.forbidden_markers.len(), 1);
        assert_eq!(file.suppressions.forbidden_markers[0].line, 4);
    }

    #[test]
    fn line_and_code_line_slicing_matches_str_lines() {
        let src = "let a = 1 // hi\r\n/* block\ncomment */ let b = 2\n";
        let file = SwiftFile::from_source(
            PathBuf::from("t.swift"),
            "t.swift".to_string(),
            src.to_string(),
            &[],
            &[],
        );
        let expected_lines: Vec<&str> = src.lines().collect();
        assert_eq!(file.line_count(), expected_lines.len());
        assert_eq!(file.lines_iter().collect::<Vec<_>>(), expected_lines);
        assert_eq!(file.line(0), "let a = 1 // hi");
        assert_eq!(file.code_line(0).trim_end(), "let a = 1");
        assert_eq!(file.code_line(1).trim(), "");
        assert_eq!(file.code_line(2).trim(), "let b = 2");
        assert_eq!(file.code_line(99), "");
    }
}
