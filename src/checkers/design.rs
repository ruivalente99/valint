use crate::config::Config;
use crate::diagnostic::{Category, Diagnostic, Severity};
use crate::files::{compile_globs, file_matches_dir_or_glob};
use crate::lexer::{slice_line_at, SwiftFile, TokenKind};
use globset::GlobSet;
use regex::{Regex, RegexSet};
use std::borrow::Cow;
use std::collections::HashSet;
use std::sync::OnceLock;

struct DesignRegexes {
    prefilter: RegexSet,
    spacing: Regex,
    radius: Regex,
    padding: Regex,
    padding_edge: Regex,
    opacity: Regex,
    sys_color: Regex,
    prominent: Regex,
    raw_color: Regex,
    fixed_font: Regex,
}

fn design_regexes() -> &'static DesignRegexes {
    static RE: OnceLock<DesignRegexes> = OnceLock::new();
    RE.get_or_init(|| DesignRegexes {
        prefilter: RegexSet::new([
            r"\.opacity\(",
            r"\.padding\(",
            r"spacing:",
            r"cornerRadius",
            r"\.foreground|Color\.",
            r"Prominent|role:",
            r"Color\(|#colorLiteral\(",
            r"\.system\(",
        ])
        .unwrap(),
        spacing: Regex::new(r"\bspacing:\s*(\d+(?:\.\d+)?)\b").unwrap(),
        radius: Regex::new(r"\bcornerRadius[:(]\s*(\d+(?:\.\d+)?)\b").unwrap(),
        padding: Regex::new(r"\.padding\(\s*(\d+(?:\.\d+)?)\s*\)").unwrap(),
        padding_edge: Regex::new(
            r"\.padding\(\s*(?:\.[A-Za-z]+|\[[^\]]+\])\s*,\s*(\d+(?:\.\d+)?)\s*\)",
        )
        .unwrap(),
        opacity: Regex::new(r"\.opacity\(\s*(\d*\.?\d+)\s*\)").unwrap(),
        sys_color: Regex::new(
            r"(?:\.foreground(?:Style|Color)\(\s*|Color)\.(primary|secondary|tertiary|quaternary)\b",
        )
        .unwrap(),
        prominent: Regex::new(r"\.(glassProminent|borderedProminent)\b|role:\s*\.confirm\b")
            .unwrap(),
        raw_color: Regex::new(
            r##"\bColor\(\s*(?:hex:\s*"[^"]*"|(?:red|white):\s*\d)|#colorLiteral\("##,
        )
        .unwrap(),
        fixed_font: Regex::new(r"\.system\(\s*size:\s*\d").unwrap(),
    })
}

/// Masks `StringSegment` interiors (preserving quotes, newlines, and byte lengths) and
/// `RegexLiteral` spans in `file.code` so design patterns inside string/regex literals
/// do not trigger false positives while `Color(hex: "...")` still matches.
fn mask_strings_and_regexes(file: &SwiftFile) -> Cow<'_, str> {
    let has_maskable = file
        .tokens
        .iter()
        .any(|t| matches!(t.kind, TokenKind::StringSegment | TokenKind::RegexLiteral));
    if !has_maskable {
        return Cow::Borrowed(&file.code);
    }
    let mut masked = file.code.as_bytes().to_vec();
    for tok in &file.tokens {
        if matches!(tok.kind, TokenKind::StringSegment | TokenKind::RegexLiteral) {
            for b in &mut masked[tok.start..tok.end] {
                if *b != b'\n' && *b != b'\r' {
                    *b = b' ';
                }
            }
        }
    }
    Cow::Owned(String::from_utf8(masked).expect("ASCII space masking preserves valid UTF-8"))
}

pub struct DesignContext<'a> {
    config: &'a Config,
    design_paths: &'a [String],
    design_globs: GlobSet,
    token_globs: GlobSet,
    tint_only_globs: GlobSet,
    sys_color_globs: GlobSet,
    allowed_spacing: HashSet<&'a str>,
    allowed_padding: HashSet<&'a str>,
    allowed_radius: HashSet<&'a str>,
    sev_spacing: Severity,
    sev_padding: Severity,
    sev_radius: Severity,
    sev_tint: Severity,
    sev_sys_color: Severity,
    sev_prominent: Severity,
    sev_raw_color: Severity,
    sev_fixed_font: Severity,
}

impl<'a> DesignContext<'a> {
    pub fn new(config: &'a Config) -> Option<Self> {
        if !config.is_category_enabled(Category::Design) {
            return None;
        }
        let cfg = &config.design;
        let design_paths = config.effective_design_paths();
        Some(Self {
            config,
            design_paths,
            design_globs: compile_globs(design_paths),
            token_globs: compile_globs(&cfg.token_paths),
            tint_only_globs: compile_globs(&cfg.tint_only_paths),
            sys_color_globs: compile_globs(&cfg.system_colors_paths),
            allowed_spacing: cfg.allowed_spacing.iter().map(String::as_str).collect(),
            allowed_padding: cfg.allowed_padding.iter().map(String::as_str).collect(),
            allowed_radius: cfg.allowed_radius.iter().map(String::as_str).collect(),
            sev_spacing: config.severity_for("design/raw-spacing", Category::Design),
            sev_padding: config.severity_for("design/raw-padding", Category::Design),
            sev_radius: config.severity_for("design/raw-radius", Category::Design),
            sev_tint: config.severity_for("design/raw-tint", Category::Design),
            sev_sys_color: config.severity_for("design/system-color", Category::Design),
            sev_prominent: config.severity_for("design/prominent-missing-tint", Category::Design),
            sev_raw_color: config.severity_for("design/raw-color-literal", Category::Design),
            sev_fixed_font: config.severity_for("design/fixed-font-size", Category::Design),
        })
    }

    pub fn check_file(&self, file: &SwiftFile, diags: &mut Vec<Diagnostic>) {
        let cfg = &self.config.design;
        let in_design =
            file_matches_dir_or_glob(&file.rel_path, self.design_paths, &self.design_globs);
        let in_tokens = !cfg.token_paths.is_empty()
            && file_matches_dir_or_glob(&file.rel_path, &cfg.token_paths, &self.token_globs);
        let in_tint_only = !cfg.tint_only_paths.is_empty()
            && file_matches_dir_or_glob(
                &file.rel_path,
                &cfg.tint_only_paths,
                &self.tint_only_globs,
            );

        if !in_design && !in_tint_only {
            return;
        }

        let check_sys_color = !cfg.system_colors_paths.is_empty()
            && file_matches_dir_or_glob(
                &file.rel_path,
                &cfg.system_colors_paths,
                &self.sys_color_globs,
            );

        let regexes = design_regexes();
        let masked = mask_strings_and_regexes(file);
        let line_count = file.line_count();
        let tint_only_mode = !in_design || in_tint_only;

        for idx in 0..line_count {
            let code_line = slice_line_at(&masked, &file.line_starts, idx);
            let line_no = idx + 1;

            if tint_only_mode {
                if let Some([min, max]) = cfg.tint_band {
                    if self.sev_tint != Severity::Off && code_line.contains(".opacity(") {
                        for cap in regexes.opacity.captures_iter(code_line) {
                            let raw = cap.get(1).unwrap().as_str();
                            if let Ok(val) = raw.parse::<f64>() {
                                if val >= min
                                    && val <= max
                                    && !file.suppressions.is_suppressed(
                                        line_no,
                                        "design/raw-tint",
                                        Category::Design,
                                    )
                                {
                                    diags.push(
                                        Diagnostic::new(
                                            &file.path,
                                            line_no,
                                            cap.get(1).unwrap().start() + 1,
                                            "design/raw-tint",
                                            Category::Design,
                                            self.sev_tint,
                                            format!(
                                                "raw opacity {} inside tint band ({}–{}) — use {}",
                                                raw, min, max, cfg.tint_token_hint
                                            ),
                                        )
                                        .with_hint(format!("Replace with {}", cfg.tint_token_hint)),
                                    );
                                }
                            }
                        }
                    }
                }
                continue;
            }

            let hits = regexes.prefilter.matches(code_line);
            if !hits.matched_any() {
                continue;
            }

            if hits.matched(0) {
                if let Some([min, max]) = cfg.tint_band {
                    if self.sev_tint != Severity::Off {
                        for cap in regexes.opacity.captures_iter(code_line) {
                            let raw = cap.get(1).unwrap().as_str();
                            if let Ok(val) = raw.parse::<f64>() {
                                if val >= min
                                    && val <= max
                                    && !file.suppressions.is_suppressed(
                                        line_no,
                                        "design/raw-tint",
                                        Category::Design,
                                    )
                                {
                                    diags.push(
                                        Diagnostic::new(
                                            &file.path,
                                            line_no,
                                            cap.get(1).unwrap().start() + 1,
                                            "design/raw-tint",
                                            Category::Design,
                                            self.sev_tint,
                                            format!(
                                                "raw opacity {} inside tint band ({}–{}) — use {}",
                                                raw, min, max, cfg.tint_token_hint
                                            ),
                                        )
                                        .with_hint(format!("Replace with {}", cfg.tint_token_hint)),
                                    );
                                }
                            }
                        }
                    }
                }
            }

            if hits.matched(1)
                && self.sev_padding != Severity::Off
                && !file
                    .suppressions
                    .is_suppressed(line_no, "design/raw-padding", Category::Design)
            {
                for cap in regexes
                    .padding
                    .captures_iter(code_line)
                    .chain(regexes.padding_edge.captures_iter(code_line))
                {
                    let val = cap.get(1).unwrap().as_str();
                    if !self.allowed_padding.contains(val) {
                        diags.push(Diagnostic::new(
                            &file.path,
                            line_no,
                            cap.get(1).unwrap().start() + 1,
                            "design/raw-padding",
                            Category::Design,
                            self.sev_padding,
                            format!("raw padding {} — use {}", val, cfg.spacing_token_hint),
                        ));
                    }
                }
            }

            if hits.matched(2)
                && self.sev_spacing != Severity::Off
                && !file
                    .suppressions
                    .is_suppressed(line_no, "design/raw-spacing", Category::Design)
            {
                for cap in regexes.spacing.captures_iter(code_line) {
                    let val = cap.get(1).unwrap().as_str();
                    if !self.allowed_spacing.contains(val) {
                        diags.push(Diagnostic::new(
                            &file.path,
                            line_no,
                            cap.get(1).unwrap().start() + 1,
                            "design/raw-spacing",
                            Category::Design,
                            self.sev_spacing,
                            format!("raw spacing {} — use {}", val, cfg.spacing_token_hint),
                        ));
                    }
                }
            }

            if hits.matched(3)
                && self.sev_radius != Severity::Off
                && !file
                    .suppressions
                    .is_suppressed(line_no, "design/raw-radius", Category::Design)
            {
                for cap in regexes.radius.captures_iter(code_line) {
                    let val = cap.get(1).unwrap().as_str();
                    if !self.allowed_radius.contains(val) {
                        diags.push(Diagnostic::new(
                            &file.path,
                            line_no,
                            cap.get(1).unwrap().start() + 1,
                            "design/raw-radius",
                            Category::Design,
                            self.sev_radius,
                            format!("raw cornerRadius {} — use {}", val, cfg.radius_token_hint),
                        ));
                    }
                }
            }

            if hits.matched(4)
                && check_sys_color
                && self.sev_sys_color != Severity::Off
                && !file.suppressions.is_suppressed(
                    line_no,
                    "design/system-color",
                    Category::Design,
                )
            {
                for cap in regexes.sys_color.captures_iter(code_line) {
                    let name = cap.get(1).unwrap().as_str();
                    diags.push(Diagnostic::new(
                        &file.path,
                        line_no,
                        cap.get(0).unwrap().start() + 1,
                        "design/system-color",
                        Category::Design,
                        self.sev_sys_color,
                        format!("system .{} — use {}", name, cfg.system_color_hint),
                    ));
                }
            }

            if hits.matched(5)
                && cfg.prominent_requires_tint
                && self.sev_prominent != Severity::Off
                && regexes.prominent.is_match(code_line)
                && !file.suppressions.is_suppressed(
                    line_no,
                    "design/prominent-missing-tint",
                    Category::Design,
                )
            {
                let start = idx.saturating_sub(cfg.prominent_window);
                let end = (idx + cfg.prominent_window + 1).min(line_count);
                let has_tint = (start..end)
                    .any(|i| slice_line_at(&masked, &file.line_starts, i).contains(".tint("));
                if !has_tint {
                    diags.push(Diagnostic::new(
                        &file.path,
                        line_no,
                        1,
                        "design/prominent-missing-tint",
                        Category::Design,
                        self.sev_prominent,
                        format!(
                            "prominent fill without .tint({}) within ±{} lines",
                            cfg.prominent_tint_hint, cfg.prominent_window
                        ),
                    ));
                }
            }

            if hits.matched(6)
                && cfg.forbid_raw_hex_colors
                && !in_tokens
                && self.sev_raw_color != Severity::Off
                && !file.suppressions.is_suppressed(
                    line_no,
                    "design/raw-color-literal",
                    Category::Design,
                )
            {
                if let Some(m) = regexes.raw_color.find(code_line) {
                    diags.push(Diagnostic::new(
                        &file.path,
                        line_no,
                        m.start() + 1,
                        "design/raw-color-literal",
                        Category::Design,
                        self.sev_raw_color,
                        "raw color literal outside design tokens — prefer a semantic color token",
                    ));
                }
            }

            if hits.matched(7)
                && self.sev_fixed_font != Severity::Off
                && !file.suppressions.is_suppressed(
                    line_no,
                    "design/fixed-font-size",
                    Category::Design,
                )
            {
                if let Some(m) = regexes.fixed_font.find(code_line) {
                    diags.push(Diagnostic::new(
                        &file.path,
                        line_no,
                        m.start() + 1,
                        "design/fixed-font-size",
                        Category::Design,
                        self.sev_fixed_font,
                        "fixed-size .system(size:) font is Dynamic Type unaware",
                    ));
                }
            }
        }
    }
}

pub fn check(config: &Config, files: &[&SwiftFile]) -> Vec<Diagnostic> {
    let Some(ctx) = DesignContext::new(config) else {
        return Vec::new();
    };
    let mut diags = Vec::new();
    for file in files {
        ctx.check_file(file, &mut diags);
    }
    diags
}
