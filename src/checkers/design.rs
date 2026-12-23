use crate::config::Config;
use crate::diagnostic::{Category, Diagnostic, Severity};
use crate::files::{compile_globs, file_matches_dir_or_glob};
use crate::lexer::SwiftFile;
use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

pub fn check(config: &Config, files: &[&SwiftFile]) -> Vec<Diagnostic> {
    if !config.is_category_enabled(Category::Design) {
        return Vec::new();
    }

    static SPACING_RE: OnceLock<Regex> = OnceLock::new();
    static RADIUS_RE: OnceLock<Regex> = OnceLock::new();
    static PADDING_RE: OnceLock<Regex> = OnceLock::new();
    static PADDING_EDGE_RE: OnceLock<Regex> = OnceLock::new();
    static OPACITY_RE: OnceLock<Regex> = OnceLock::new();
    static SYS_COLOR_RE: OnceLock<Regex> = OnceLock::new();
    static PROMINENT_RE: OnceLock<Regex> = OnceLock::new();
    static RAW_COLOR_RE: OnceLock<Regex> = OnceLock::new();
    static FIXED_FONT_RE: OnceLock<Regex> = OnceLock::new();

    let spacing_re =
        SPACING_RE.get_or_init(|| Regex::new(r"\bspacing:\s*(\d+(?:\.\d+)?)\b").unwrap());
    let radius_re =
        RADIUS_RE.get_or_init(|| Regex::new(r"\bcornerRadius[:(]\s*(\d+(?:\.\d+)?)\b").unwrap());
    let padding_re =
        PADDING_RE.get_or_init(|| Regex::new(r"\.padding\(\s*(\d+(?:\.\d+)?)\s*\)").unwrap());
    let padding_edge_re = PADDING_EDGE_RE.get_or_init(|| {
        Regex::new(r"\.padding\(\s*(?:\.[A-Za-z]+|\[[^\]]+\])\s*,\s*(\d+(?:\.\d+)?)\s*\)").unwrap()
    });
    let opacity_re =
        OPACITY_RE.get_or_init(|| Regex::new(r"\.opacity\(\s*(\d*\.?\d+)\s*\)").unwrap());
    let sys_color_re = SYS_COLOR_RE.get_or_init(|| {
        Regex::new(r"(?:\.foreground(?:Style|Color)\(\s*|Color)\.(primary|secondary|tertiary|quaternary)\b").unwrap()
    });
    let prominent_re = PROMINENT_RE.get_or_init(|| {
        Regex::new(r"\.(glassProminent|borderedProminent)\b|role:\s*\.confirm\b").unwrap()
    });
    let raw_color_re = RAW_COLOR_RE.get_or_init(|| {
        Regex::new(r##"\bColor\(\s*(?:hex:\s*"[^"]*"|(?:red|white):\s*\d)|#colorLiteral\("##)
            .unwrap()
    });
    let fixed_font_re =
        FIXED_FONT_RE.get_or_init(|| Regex::new(r"\.system\(\s*size:\s*\d").unwrap());

    let cfg = &config.design;
    let design_paths = config.effective_design_paths();
    let design_globs = compile_globs(design_paths);
    let token_globs = compile_globs(&cfg.token_paths);
    let tint_only_globs = compile_globs(&cfg.tint_only_paths);
    let sys_color_globs = compile_globs(&cfg.system_colors_paths);

    let allowed_spacing: HashSet<&str> = cfg.allowed_spacing.iter().map(String::as_str).collect();
    let allowed_padding: HashSet<&str> = cfg.allowed_padding.iter().map(String::as_str).collect();
    let allowed_radius: HashSet<&str> = cfg.allowed_radius.iter().map(String::as_str).collect();

    let sev_spacing = config.severity_for("design/raw-spacing", Category::Design);
    let sev_padding = config.severity_for("design/raw-padding", Category::Design);
    let sev_radius = config.severity_for("design/raw-radius", Category::Design);
    let sev_tint = config.severity_for("design/raw-tint", Category::Design);
    let sev_sys_color = config.severity_for("design/system-color", Category::Design);
    let sev_prominent = config.severity_for("design/prominent-missing-tint", Category::Design);
    let sev_raw_color = config.severity_for("design/raw-color-literal", Category::Design);
    let sev_fixed_font = config.severity_for("design/fixed-font-size", Category::Design);

    let mut diags = Vec::new();

    for file in files {
        let in_design = file_matches_dir_or_glob(&file.rel_path, design_paths, &design_globs);
        let in_tokens = !cfg.token_paths.is_empty()
            && file_matches_dir_or_glob(&file.rel_path, &cfg.token_paths, &token_globs);
        let in_tint_only = !cfg.tint_only_paths.is_empty()
            && file_matches_dir_or_glob(&file.rel_path, &cfg.tint_only_paths, &tint_only_globs);

        if !in_design && !in_tint_only {
            continue;
        }

        let check_sys_color = !cfg.system_colors_paths.is_empty()
            && file_matches_dir_or_glob(&file.rel_path, &cfg.system_colors_paths, &sys_color_globs);

        for (idx, code_line) in file.code_lines.iter().enumerate() {
            let line_no = idx + 1;

            // Tint band check applies to both design paths and tint_only_paths
            if let Some([min, max]) = cfg.tint_band {
                if sev_tint != Severity::Off {
                    for cap in opacity_re.captures_iter(code_line) {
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
                                        sev_tint,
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

            if !in_design || in_tint_only {
                continue;
            }

            if sev_padding != Severity::Off
                && !file
                    .suppressions
                    .is_suppressed(line_no, "design/raw-padding", Category::Design)
            {
                for cap in padding_re
                    .captures_iter(code_line)
                    .chain(padding_edge_re.captures_iter(code_line))
                {
                    let val = cap.get(1).unwrap().as_str();
                    if !allowed_padding.contains(val) {
                        diags.push(Diagnostic::new(
                            &file.path,
                            line_no,
                            cap.get(1).unwrap().start() + 1,
                            "design/raw-padding",
                            Category::Design,
                            sev_padding,
                            format!("raw padding {} — use {}", val, cfg.spacing_token_hint),
                        ));
                    }
                }
            }

            if sev_spacing != Severity::Off
                && !file
                    .suppressions
                    .is_suppressed(line_no, "design/raw-spacing", Category::Design)
            {
                for cap in spacing_re.captures_iter(code_line) {
                    let val = cap.get(1).unwrap().as_str();
                    if !allowed_spacing.contains(val) {
                        diags.push(Diagnostic::new(
                            &file.path,
                            line_no,
                            cap.get(1).unwrap().start() + 1,
                            "design/raw-spacing",
                            Category::Design,
                            sev_spacing,
                            format!("raw spacing {} — use {}", val, cfg.spacing_token_hint),
                        ));
                    }
                }
            }

            if sev_radius != Severity::Off
                && !file
                    .suppressions
                    .is_suppressed(line_no, "design/raw-radius", Category::Design)
            {
                for cap in radius_re.captures_iter(code_line) {
                    let val = cap.get(1).unwrap().as_str();
                    if !allowed_radius.contains(val) {
                        diags.push(Diagnostic::new(
                            &file.path,
                            line_no,
                            cap.get(1).unwrap().start() + 1,
                            "design/raw-radius",
                            Category::Design,
                            sev_radius,
                            format!("raw cornerRadius {} — use {}", val, cfg.radius_token_hint),
                        ));
                    }
                }
            }

            if check_sys_color
                && sev_sys_color != Severity::Off
                && !file.suppressions.is_suppressed(
                    line_no,
                    "design/system-color",
                    Category::Design,
                )
            {
                for cap in sys_color_re.captures_iter(code_line) {
                    let name = cap.get(1).unwrap().as_str();
                    diags.push(Diagnostic::new(
                        &file.path,
                        line_no,
                        cap.get(0).unwrap().start() + 1,
                        "design/system-color",
                        Category::Design,
                        sev_sys_color,
                        format!("system .{} — use {}", name, cfg.system_color_hint),
                    ));
                }
            }

            if cfg.prominent_requires_tint
                && sev_prominent != Severity::Off
                && prominent_re.is_match(code_line)
                && !file.suppressions.is_suppressed(
                    line_no,
                    "design/prominent-missing-tint",
                    Category::Design,
                )
            {
                let start = idx.saturating_sub(cfg.prominent_window);
                let end = (idx + cfg.prominent_window + 1).min(file.code_lines.len());
                let has_tint = file.code_lines[start..end]
                    .iter()
                    .any(|l| l.contains(".tint("));
                if !has_tint {
                    diags.push(Diagnostic::new(
                        &file.path,
                        line_no,
                        1,
                        "design/prominent-missing-tint",
                        Category::Design,
                        sev_prominent,
                        format!(
                            "prominent fill without .tint({}) within ±{} lines",
                            cfg.prominent_tint_hint, cfg.prominent_window
                        ),
                    ));
                }
            }

            if cfg.forbid_raw_hex_colors
                && !in_tokens
                && sev_raw_color != Severity::Off
                && !file.suppressions.is_suppressed(
                    line_no,
                    "design/raw-color-literal",
                    Category::Design,
                )
            {
                if let Some(m) = raw_color_re.find(code_line) {
                    diags.push(Diagnostic::new(
                        &file.path,
                        line_no,
                        m.start() + 1,
                        "design/raw-color-literal",
                        Category::Design,
                        sev_raw_color,
                        "raw color literal outside design tokens — prefer a semantic color token",
                    ));
                }
            }

            if sev_fixed_font != Severity::Off
                && !file.suppressions.is_suppressed(
                    line_no,
                    "design/fixed-font-size",
                    Category::Design,
                )
            {
                if let Some(m) = fixed_font_re.find(code_line) {
                    diags.push(Diagnostic::new(
                        &file.path,
                        line_no,
                        m.start() + 1,
                        "design/fixed-font-size",
                        Category::Design,
                        sev_fixed_font,
                        "fixed-size .system(size:) font is Dynamic Type unaware",
                    ));
                }
            }
        }
    }

    diags
}
