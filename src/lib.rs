pub mod checkers;
pub mod config;
pub mod diagnostic;
pub mod files;
pub mod format;
pub mod lang;
pub mod lexer;

use checkers::i18n::FixStats;
use config::Config;
use diagnostic::{Category, Diagnostic, Severity};
use files::{compile_globs, discover_swift_files, load_swift_files_parallel};
use lexer::SwiftFile;
use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default)]
pub struct CheckOptions {
    pub only: Option<HashSet<Category>>,
    pub skip: HashSet<Category>,
    pub extra_paths: Vec<String>,
    pub strict: bool,
}

impl CheckOptions {
    pub fn includes(&self, cat: Category) -> bool {
        if self.skip.contains(&cat) {
            return false;
        }
        match &self.only {
            Some(only) => only.contains(&cat),
            None => true,
        }
    }
}

#[derive(Debug, Clone)]
pub struct CheckReport {
    pub diagnostics: Vec<Diagnostic>,
    pub files_scanned: usize,
    pub elapsed: Duration,
}

impl CheckReport {
    pub fn error_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count()
    }

    pub fn warning_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Warning)
            .count()
    }

    pub fn info_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Info)
            .count()
    }

    pub fn has_failure(&self, strict: bool) -> bool {
        self.error_count() > 0 || (strict && self.warning_count() > 0)
    }
}

pub struct ValintEngine {
    pub root: PathBuf,
    pub config_path: Option<PathBuf>,
    pub config: Config,
}

impl ValintEngine {
    pub fn from_root(root: &Path, explicit_config: Option<&Path>) -> Result<Self, String> {
        let (config, config_path, resolved_root) = Config::discover(root, explicit_config)?;
        Ok(Self {
            root: resolved_root,
            config_path,
            config,
        })
    }

    pub fn from_config(root: PathBuf, config: Config) -> Self {
        Self {
            root,
            config_path: None,
            config,
        }
    }

    fn collect_all_dirs(&self, opts: &CheckOptions) -> Vec<String> {
        if !opts.extra_paths.is_empty() {
            return opts.extra_paths.clone();
        }
        let mut dirs: Vec<String> = Vec::new();
        let mut push = |items: &[String]| {
            for item in items {
                if !dirs.contains(item) {
                    dirs.push(item.clone());
                }
            }
        };
        push(&self.config.project.sources);
        push(&self.config.project.tests);
        push(&self.config.design.paths);
        push(&self.config.design.tint_only_paths);
        push(&self.config.strings.ui_paths);
        push(&self.config.strings.comment_paths);
        push(&self.config.logs.paths);
        push(&self.config.swift.paths);
        push(&self.config.numbers.paths);
        push(&self.config.tests.paths);
        push(&self.config.a11y.paths);
        dirs
    }

    fn load_files(&self, opts: &CheckOptions) -> BTreeMap<String, SwiftFile> {
        let dirs = self.collect_all_dirs(opts);
        let exclude = compile_globs(&self.config.project.exclude);
        let discovered = discover_swift_files(&self.root, &dirs, &exclude);
        load_swift_files_parallel(
            &self.root,
            &discovered,
            &self.config.project.ignore_aliases,
            &self.config.project.forbidden_ignores,
        )
    }

    pub fn check(&self, opts: &CheckOptions) -> CheckReport {
        let start = Instant::now();
        let loaded = self.load_files(opts);
        let files: Vec<&SwiftFile> = loaded.values().collect();
        let files_scanned = files.len();

        let mut diagnostics = Vec::new();

        // Always load catalog keys if i18n, strings, or a11y will run
        let run_i18n = opts.includes(Category::I18n);
        let run_strings = opts.includes(Category::Strings);
        let run_a11y = opts.includes(Category::A11y);
        let (i18n_diags, catalog_keys) = if run_i18n || run_strings || run_a11y {
            let src_globs = compile_globs(&self.config.project.sources);
            let src_files: Vec<&SwiftFile> = files
                .iter()
                .copied()
                .filter(|f| {
                    files::file_matches_dir_or_glob(
                        &f.rel_path,
                        &self.config.project.sources,
                        &src_globs,
                    )
                })
                .collect();
            let (d, keys) = checkers::i18n::check(&self.root, &self.config, &src_files);
            (if run_i18n { d } else { Vec::new() }, keys)
        } else {
            (Vec::new(), HashSet::new())
        };
        diagnostics.extend(i18n_diags);

        if opts.includes(Category::Design) {
            diagnostics.extend(checkers::design::check(&self.config, &files));
        }
        if run_strings {
            diagnostics.extend(checkers::strings::check(
                &self.config,
                &files,
                &catalog_keys,
            ));
        }
        if opts.includes(Category::Logs) {
            diagnostics.extend(checkers::logs::check(&self.config, &files));
        }
        if opts.includes(Category::Swift) {
            diagnostics.extend(checkers::swift::check(&self.config, &files));
        }
        if opts.includes(Category::Numbers) {
            diagnostics.extend(checkers::numbers::check(&self.config, &files));
        }
        if opts.includes(Category::Tests) {
            diagnostics.extend(checkers::tests::check(&self.config, &files));
        }
        if run_a11y {
            diagnostics.extend(checkers::a11y::check(&self.config, &files, &catalog_keys));
        }
        if opts.includes(Category::Spec) {
            diagnostics.extend(checkers::spec::check(&self.root, &self.config));
        }

        // Deterministic output order: path, line, col, rule
        diagnostics.sort_by(|a, b| {
            a.path
                .cmp(&b.path)
                .then_with(|| a.line.cmp(&b.line))
                .then_with(|| a.col.cmp(&b.col))
                .then_with(|| a.rule.cmp(&b.rule))
        });

        CheckReport {
            diagnostics,
            files_scanned,
            elapsed: start.elapsed(),
        }
    }

    pub fn fix(&self) -> Result<Vec<FixStats>, String> {
        let loaded = self.load_files(&CheckOptions::default());
        let src_globs = compile_globs(&self.config.project.sources);
        let src_files: Vec<&SwiftFile> = loaded
            .values()
            .filter(|f| {
                files::file_matches_dir_or_glob(
                    &f.rel_path,
                    &self.config.project.sources,
                    &src_globs,
                )
            })
            .collect();
        checkers::i18n::fix_catalogs(&self.root, &self.config, &src_files)
    }
}
