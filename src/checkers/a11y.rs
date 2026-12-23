use crate::config::Config;
use crate::diagnostic::{Category, Diagnostic, Severity};
use crate::files::{compile_globs, file_matches_dir_or_glob};
use crate::lexer::SwiftFile;
use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

pub fn check(
    config: &Config,
    files: &[&SwiftFile],
    catalog_keys: &HashSet<String>,
) -> Vec<Diagnostic> {
    if !config.is_category_enabled(Category::A11y) {
        return Vec::new();
    }

    static LABEL_LITERAL_RE: OnceLock<Regex> = OnceLock::new();
    static VIEW_STRUCT_RE: OnceLock<Regex> = OnceLock::new();
    static FIXED_FONT_RE: OnceLock<Regex> = OnceLock::new();
    static A11Y_MOD_RE: OnceLock<Regex> = OnceLock::new();

    let label_re = LABEL_LITERAL_RE
        .get_or_init(|| Regex::new(r#"\.accessibilityLabel\(\s*"([^"\\]+)"\s*\)"#).unwrap());
    let view_struct_re = VIEW_STRUCT_RE.get_or_init(|| {
        Regex::new(r"(?m)^(?:public |private |internal |fileprivate )?struct (\w+):\s*View\s*\{")
            .unwrap()
    });
    let fixed_font_re =
        FIXED_FONT_RE.get_or_init(|| Regex::new(r"\.system\(\s*size:\s*\d").unwrap());
    let a11y_mod_re =
        A11Y_MOD_RE.get_or_init(|| Regex::new(r"accessibility(?:Value|Label)\(").unwrap());

    let cfg = &config.a11y;
    let paths = config.effective_a11y_paths();
    let globs = compile_globs(paths);
    let kit_globs = compile_globs(&cfg.kit_paths);

    let sev_label = config.severity_for("a11y/unlocalized-label", Category::A11y);
    let sev_chart = config.severity_for("a11y/silent-chart", Category::A11y);
    let sev_sensitive = config.severity_for("a11y/unmasked-sensitive-value", Category::A11y);
    let sev_dep = config.severity_for("a11y/missing-view-dependency", Category::A11y);
    let sev_fixed_font = config.severity_for("a11y/fixed-font-size", Category::A11y);

    let compiled_sensitive: Vec<(Regex, &[String], Option<&str>)> = cfg
        .sensitive_formatters
        .iter()
        .filter_map(|r| {
            let re = Regex::new(&r.pattern).ok()?;
            Some((re, r.guards.as_slice(), r.message.as_deref()))
        })
        .collect();

    let compiled_deps: Vec<_> = cfg
        .view_dependencies
        .iter()
        .filter_map(|r| {
            let trigger = Regex::new(&r.trigger).ok()?;
            let globs = compile_globs(&r.paths);
            Some((r, trigger, globs))
        })
        .collect();

    let has_catalogs = !config.i18n.catalogs.is_empty();
    let mut diags = Vec::new();

    for file in files {
        if !file_matches_dir_or_glob(&file.rel_path, paths, &globs) {
            continue;
        }
        let in_kit = !cfg.kit_paths.is_empty()
            && file_matches_dir_or_glob(&file.rel_path, &cfg.kit_paths, &kit_globs);

        // .accessibilityLabel("literal") must be in catalog
        if has_catalogs && sev_label != Severity::Off {
            for (idx, code_line) in file.code_lines.iter().enumerate() {
                let line_no = idx + 1;
                if file.suppressions.is_suppressed(
                    line_no,
                    "a11y/unlocalized-label",
                    Category::A11y,
                ) {
                    continue;
                }
                for cap in label_re.captures_iter(code_line) {
                    let lit = &cap[1];
                    if catalog_keys.contains(lit) {
                        continue;
                    }
                    let sev = if in_kit {
                        Severity::Warning.min(sev_label)
                    } else {
                        sev_label
                    };
                    let msg = if in_kit {
                        format!("kit a11y label \"{}\" is unlocalized (not in catalog)", lit)
                    } else {
                        format!("a11y label \"{}\" is not a catalog key", lit)
                    };
                    diags.push(Diagnostic::new(
                        &file.path,
                        line_no,
                        cap.get(0).unwrap().start() + 1,
                        "a11y/unlocalized-label",
                        Category::A11y,
                        sev,
                        msg,
                    ));
                }
            }
        }

        // Silent chart check
        if sev_chart != Severity::Off
            && !cfg.chart_marks.is_empty()
            && cfg.chart_marks.iter().any(|m| file.content.contains(m))
            && !file.content.contains(".accessibilityLabel")
            && !file
                .suppressions
                .is_suppressed(1, "a11y/silent-chart", Category::A11y)
        {
            diags.push(Diagnostic::new(
                &file.path,
                1,
                1,
                "a11y/silent-chart",
                Category::A11y,
                sev_chart,
                "chart marks with no .accessibilityLabel — silent for VoiceOver",
            ));
        }

        // Unmasked sensitive formatter in accessibilityLabel/Value
        if sev_sensitive != Severity::Off && !compiled_sensitive.is_empty() {
            for (idx, code_line) in file.code_lines.iter().enumerate() {
                if !a11y_mod_re.is_match(code_line) {
                    continue;
                }
                let line_no = idx + 1;
                if file.suppressions.is_suppressed(
                    line_no,
                    "a11y/unmasked-sensitive-value",
                    Category::A11y,
                ) {
                    continue;
                }
                for (re, guards, msg_override) in &compiled_sensitive {
                    if re.is_match(code_line)
                        && !guards.iter().any(|g| code_line.contains(g.as_str()))
                    {
                        let msg = msg_override.unwrap_or(
                            "sensitive formatted value in a11y modifier without privacy guard",
                        );
                        diags.push(Diagnostic::new(
                            &file.path,
                            line_no,
                            1,
                            "a11y/unmasked-sensitive-value",
                            Category::A11y,
                            sev_sensitive,
                            msg,
                        ));
                    }
                }
            }
        }

        // Per-view dependency rules (e.g. MaskedSpeech requires @Environment(\.appLanguage))
        if sev_dep != Severity::Off && !compiled_deps.is_empty() {
            let bounds: Vec<(usize, String)> = view_struct_re
                .captures_iter(&file.content)
                .map(|c| (c.get(0).unwrap().start(), c[1].to_string()))
                .collect();

            for (dep_cfg, trigger_re, dep_globs) in &compiled_deps {
                if !dep_cfg.paths.is_empty()
                    && !file_matches_dir_or_glob(&file.rel_path, &dep_cfg.paths, dep_globs)
                {
                    continue;
                }
                for (i, (start, name)) in bounds.iter().enumerate() {
                    let end = bounds
                        .get(i + 1)
                        .map(|(s, _)| *s)
                        .unwrap_or(file.content.len());
                    let body = &file.content[*start..end];
                    if trigger_re.is_match(body) && !body.contains(&dep_cfg.required) {
                        let line_no = file.content[..*start].matches('\n').count() + 1;
                        if !file.suppressions.is_suppressed(
                            line_no,
                            "a11y/missing-view-dependency",
                            Category::A11y,
                        ) {
                            let msg = if dep_cfg.message.is_empty() {
                                format!(
                                    "{} matches `{}` without `{}`",
                                    name, dep_cfg.trigger, dep_cfg.required
                                )
                            } else {
                                format!("{}: {}", name, dep_cfg.message)
                            };
                            diags.push(Diagnostic::new(
                                &file.path,
                                line_no,
                                1,
                                "a11y/missing-view-dependency",
                                Category::A11y,
                                sev_dep,
                                msg,
                            ));
                        }
                    }
                }
            }
        }

        // Fixed font size (Dynamic Type unaware)
        if sev_fixed_font != Severity::Off {
            for (idx, code_line) in file.code_lines.iter().enumerate() {
                let line_no = idx + 1;
                if let Some(m) = fixed_font_re.find(code_line) {
                    if !file.suppressions.is_suppressed(
                        line_no,
                        "a11y/fixed-font-size",
                        Category::A11y,
                    ) {
                        diags.push(Diagnostic::new(
                            &file.path,
                            line_no,
                            m.start() + 1,
                            "a11y/fixed-font-size",
                            Category::A11y,
                            sev_fixed_font,
                            "fixed-size .system(size:) font is Dynamic Type unaware",
                        ));
                    }
                }
            }
        }
    }

    diags
}
