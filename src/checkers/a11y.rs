use crate::config::{Config, ViewDependencyRule};
use crate::diagnostic::{Category, Diagnostic, Severity};
use crate::files::{compile_globs, file_matches_dir_or_glob};
use crate::lexer::SwiftFile;
use globset::GlobSet;
use regex::Regex;
use std::collections::HashSet;
use std::sync::OnceLock;

struct A11yRegexes {
    label: Regex,
    view_struct: Regex,
    fixed_font: Regex,
    a11y_mod: Regex,
}

fn a11y_regexes() -> &'static A11yRegexes {
    static RE: OnceLock<A11yRegexes> = OnceLock::new();
    RE.get_or_init(|| A11yRegexes {
        label: Regex::new(r#"\.accessibilityLabel\(\s*"([^"\\]+)"\s*\)"#).unwrap(),
        view_struct: Regex::new(
            r"(?m)^(?:public |private |internal |fileprivate )?struct (\w+):\s*View\s*\{",
        )
        .unwrap(),
        fixed_font: Regex::new(r"\.system\(\s*size:\s*\d").unwrap(),
        a11y_mod: Regex::new(r"accessibility(?:Value|Label)\(").unwrap(),
    })
}

pub struct A11yContext<'a> {
    config: &'a Config,
    catalog_keys: &'a HashSet<String>,
    paths: &'a [String],
    globs: GlobSet,
    kit_globs: GlobSet,
    sev_label: Severity,
    sev_chart: Severity,
    sev_sensitive: Severity,
    sev_dep: Severity,
    sev_fixed_font: Severity,
    compiled_sensitive: Vec<(Regex, &'a [String], Option<&'a str>)>,
    compiled_deps: Vec<(&'a ViewDependencyRule, Regex, GlobSet)>,
    has_catalogs: bool,
}

impl<'a> A11yContext<'a> {
    pub fn new(config: &'a Config, catalog_keys: &'a HashSet<String>) -> Option<Self> {
        if !config.is_category_enabled(Category::A11y) {
            return None;
        }
        let cfg = &config.a11y;
        let paths = config.effective_a11y_paths();

        let compiled_sensitive = cfg
            .sensitive_formatters
            .iter()
            .filter_map(|r| {
                let re = Regex::new(&r.pattern).ok()?;
                Some((re, r.guards.as_slice(), r.message.as_deref()))
            })
            .collect();

        let compiled_deps = cfg
            .view_dependencies
            .iter()
            .filter_map(|r| {
                let trigger = Regex::new(&r.trigger).ok()?;
                let globs = compile_globs(&r.paths);
                Some((r, trigger, globs))
            })
            .collect();

        Some(Self {
            config,
            catalog_keys,
            paths,
            globs: compile_globs(paths),
            kit_globs: compile_globs(&cfg.kit_paths),
            sev_label: config.severity_for("a11y/unlocalized-label", Category::A11y),
            sev_chart: config.severity_for("a11y/silent-chart", Category::A11y),
            sev_sensitive: config.severity_for("a11y/unmasked-sensitive-value", Category::A11y),
            sev_dep: config.severity_for("a11y/missing-view-dependency", Category::A11y),
            sev_fixed_font: config.severity_for("a11y/fixed-font-size", Category::A11y),
            compiled_sensitive,
            compiled_deps,
            has_catalogs: !config.i18n.catalogs.is_empty(),
        })
    }

    pub fn check_file(&self, file: &SwiftFile, diags: &mut Vec<Diagnostic>) {
        if !file_matches_dir_or_glob(&file.rel_path, self.paths, &self.globs) {
            return;
        }

        let cfg = &self.config.a11y;
        let regexes = a11y_regexes();
        let in_kit = !cfg.kit_paths.is_empty()
            && file_matches_dir_or_glob(&file.rel_path, &cfg.kit_paths, &self.kit_globs);

        // Silent chart check
        if self.sev_chart != Severity::Off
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
                self.sev_chart,
                "chart marks with no .accessibilityLabel — silent for VoiceOver",
            ));
        }

        // Single line pass for label literal, sensitive formatter, and fixed font size
        let check_label = self.has_catalogs && self.sev_label != Severity::Off;
        let check_sensitive =
            self.sev_sensitive != Severity::Off && !self.compiled_sensitive.is_empty();
        let check_fixed = self.sev_fixed_font != Severity::Off;

        if check_label || check_sensitive || check_fixed {
            for (idx, code_line) in file.code_lines_iter().enumerate() {
                let line_no = idx + 1;

                if check_label
                    && code_line.contains(".accessibilityLabel(")
                    && !file.suppressions.is_suppressed(
                        line_no,
                        "a11y/unlocalized-label",
                        Category::A11y,
                    )
                {
                    for cap in regexes.label.captures_iter(code_line) {
                        let lit = &cap[1];
                        if self.catalog_keys.contains(lit) {
                            continue;
                        }
                        let sev = if in_kit {
                            Severity::Warning.min(self.sev_label)
                        } else {
                            self.sev_label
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

                if check_sensitive
                    && code_line.contains("accessibility")
                    && regexes.a11y_mod.is_match(code_line)
                    && !file.suppressions.is_suppressed(
                        line_no,
                        "a11y/unmasked-sensitive-value",
                        Category::A11y,
                    )
                {
                    for (re, guards, msg_override) in &self.compiled_sensitive {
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
                                self.sev_sensitive,
                                msg,
                            ));
                        }
                    }
                }

                if check_fixed && code_line.contains(".system(") {
                    if let Some(m) = regexes.fixed_font.find(code_line) {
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
                                self.sev_fixed_font,
                                "fixed-size .system(size:) font is Dynamic Type unaware",
                            ));
                        }
                    }
                }
            }
        }

        // Per-view dependency rules (e.g. MaskedSpeech requires @Environment(\.appLanguage))
        if self.sev_dep != Severity::Off && !self.compiled_deps.is_empty() {
            let matching_deps: Vec<_> = self
                .compiled_deps
                .iter()
                .filter(|(dep_cfg, _, dep_globs)| {
                    dep_cfg.paths.is_empty()
                        || file_matches_dir_or_glob(&file.rel_path, &dep_cfg.paths, dep_globs)
                })
                .collect();

            if !matching_deps.is_empty() && file.content.contains(": View") {
                let bounds: Vec<(usize, String)> = regexes
                    .view_struct
                    .captures_iter(&file.content)
                    .map(|c| (c.get(0).unwrap().start(), c[1].to_string()))
                    .collect();

                for (dep_cfg, trigger_re, _) in matching_deps {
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
                                    self.sev_dep,
                                    msg,
                                ));
                            }
                        }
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
    let Some(ctx) = A11yContext::new(config, catalog_keys) else {
        return Vec::new();
    };
    let mut diags = Vec::new();
    for file in files {
        ctx.check_file(file, &mut diags);
    }
    diags
}
