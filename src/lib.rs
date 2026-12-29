//! Fast, configurable multi-category Swift & Xcode linter library and CLI.
//!
//! `valint` analyzes Swift source files, `.xcstrings` localization catalogs, and
//! XcodeGen project specs across nine rule categories (`design`, `i18n`,
//! `strings`, `logs`, `swift`, `numbers`, `tests`, `a11y`, and `spec`). It runs
//! completely synchronously with Rayon parallelism and zero async runtime.
//!
//! # Feature Flags
//!
//! - `cli` (enabled by default): builds the `valint` binary and pulls in CLI
//!   terminal dependencies.
//!
//! Library consumers that do not need the command-line executable can disable
//! default features for minimal dependencies:
//!
//! <!-- x-release-please-start-version -->
//! ```toml
//! [dependencies]
//! valint = { version = "0.4.0", default-features = false }
//! ```
//! <!-- x-release-please-end -->
//!
//! # Quickstart
//!
//! Build an engine directly from an in-memory [`Config`] and run a check:
//!
//! ```
//! use std::fs;
//! use valint::{
//!     format_diagnostics, Category, CheckOptions, Config, OutputFormat, ValintEngine,
//! };
//!
//! let root = std::env::temp_dir().join(format!("valint-doctest-{}", std::process::id()));
//! let _ = fs::remove_dir_all(&root);
//! fs::create_dir_all(root.join("Sources")).unwrap();
//! fs::write(root.join("Sources/App.swift"), "let answer = \"ready\"\n").unwrap();
//!
//! let mut config = Config::default();
//! config.project.sources = vec!["Sources".to_string()];
//!
//! let engine = ValintEngine::from_config(root.clone(), config);
//! let opts = CheckOptions::default()
//!     .with_only([Category::Swift])
//!     .with_strict(true);
//! let report = engine.check(&opts);
//!
//! assert_eq!(report.files_scanned, 1);
//! assert!(!report.has_failure(opts.strict));
//!
//! let rendered = format_diagnostics(
//!     &report.diagnostics,
//!     OutputFormat::Summary,
//!     &engine.root,
//!     report.files_scanned,
//!     report.elapsed,
//! );
//! assert!(rendered.contains("valint summary:"));
//!
//! let _ = fs::remove_dir_all(&root);
//! ```
//!
//! Or discover `.valintconfig` automatically from a project directory:
//!
//! ```no_run
//! use std::path::Path;
//! use valint::{format_diagnostics, Category, CheckOptions, OutputFormat, ValintEngine};
//!
//! # fn main() -> Result<(), String> {
//! let engine = ValintEngine::from_root(Path::new("."), None)?;
//! let opts = CheckOptions::default().with_skip([Category::Spec]);
//! let report = engine.check(&opts);
//!
//! let output = format_diagnostics(
//!     &report.diagnostics,
//!     OutputFormat::Cli,
//!     &engine.root,
//!     report.files_scanned,
//!     report.elapsed,
//! );
//! print!("{output}");
//! # Ok(())
//! # }
//! ```
//!
//! # Architecture Overview
//!
//! - [`checkers`]: Category-specific rule implementations (`design`, `i18n`,
//!   `strings`, `logs`, `swift`, `numbers`, `tests`, `a11y`, and `spec`).
//! - [`config`]: `.valintconfig` discovery, TOML schema, validation, and
//!   starter config generation.
//! - [`config_ops`]: Comment-preserving TOML editing and smart configuration
//!   recommendations.
//! - [`diagnostic`]: Core types ([`Diagnostic`], [`Category`], [`Severity`],
//!   [`RuleMeta`]) and the full [`ALL_RULES`] registry.
//! - [`files`]: Glob compilation, directory walking, and parallel Swift file
//!   loading.
//! - [`format`](mod@format): Rendering diagnostics in CLI, Xcode, JSON, GitHub Actions, and
//!   summary formats.
//! - [`lang`]: Lightweight language and accent detection helpers for copy,
//!   comment, and log checks.
//! - [`lexer`]: Single-pass Swift tokenizer/scanner capturing literals,
//!   comments, declarations, and inline ignore directives.

pub mod baseline;
pub mod cache;
pub mod checkers;
pub mod config;
pub mod config_ops;
pub mod diagnostic;
pub mod files;
pub mod format;
pub mod git_diff;
pub mod lang;
pub mod lexer;

pub use baseline::Baseline;
pub use cache::{check_with_cache, CacheStats, LintCache};
pub use checkers::i18n::FixStats;
pub use config::{Config, DoctorIssue, CONFIG_FILE_NAME};
pub use config_ops::{
    apply_config_patches, apply_recommendations, get_config_key, recommend_config,
    set_category_enabled, set_config_key, set_rule_severity, unset_config_key, ConfigPatch,
    Recommendation, RecommendationImpact,
};
pub use diagnostic::{Category, Diagnostic, RuleMeta, Severity, ALL_RULES};
pub use format::{format_diagnostics, OutputFormat};

use files::{compile_globs, discover_swift_files, file_matches_dir_or_glob, rel_string};
use lexer::SwiftFile;
use rayon::prelude::*;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

/// Runtime options controlling which categories and paths [`ValintEngine::check`] runs.
#[derive(Debug, Clone, Default)]
pub struct CheckOptions {
    /// If `Some`, run only the categories contained in this set.
    pub only: Option<HashSet<Category>>,
    /// Categories to exclude, taking precedence over [`Self::only`].
    pub skip: HashSet<Category>,
    /// Overrides which directories or globs are discovered and loaded for scanning.
    ///
    /// Note that individual checkers still apply their configured path filters
    /// to the loaded files.
    pub extra_paths: Vec<String>,
    /// Treat warnings as failures when evaluating [`CheckReport::has_failure`].
    pub strict: bool,
}

impl CheckOptions {
    /// Restricts execution to the specified categories.
    ///
    /// Replaces any previous [`Self::only`] filter. Categories present in
    /// [`Self::skip`] remain excluded.
    pub fn with_only(mut self, categories: impl IntoIterator<Item = Category>) -> Self {
        self.only = Some(categories.into_iter().collect());
        self
    }

    /// Excludes the specified categories from execution.
    ///
    /// Extends [`Self::skip`] and takes precedence over [`Self::only`].
    pub fn with_skip(mut self, categories: impl IntoIterator<Item = Category>) -> Self {
        self.skip.extend(categories);
        self
    }

    /// Controls whether warnings are treated as failures.
    pub fn with_strict(mut self, strict: bool) -> Self {
        self.strict = strict;
        self
    }

    /// Overrides the directories or globs discovered for file loading.
    pub fn with_extra_paths<I, S>(mut self, paths: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.extra_paths = paths.into_iter().map(Into::into).collect();
        self
    }

    /// Returns `true` if `cat` should run under the current `only` and `skip` filters.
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

/// Summary and sorted diagnostics produced by [`ValintEngine::check`].
#[derive(Debug, Clone)]
pub struct CheckReport {
    /// Diagnostics sorted deterministically by path, line, column, and rule ID.
    pub diagnostics: Vec<Diagnostic>,
    /// Total number of Swift files loaded and scanned.
    pub files_scanned: usize,
    /// Wall-clock duration spent loading files and running checkers.
    pub elapsed: Duration,
}

impl CheckReport {
    /// Returns the number of diagnostics with [`Severity::Error`].
    pub fn error_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .count()
    }

    /// Returns the number of diagnostics with [`Severity::Warning`].
    pub fn warning_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Warning)
            .count()
    }

    /// Returns the number of diagnostics with [`Severity::Info`].
    pub fn info_count(&self) -> usize {
        self.diagnostics
            .iter()
            .filter(|d| d.severity == Severity::Info)
            .count()
    }

    /// Returns `true` if the report contains errors, or warnings when `strict` is `true`.
    pub fn has_failure(&self, strict: bool) -> bool {
        self.error_count() > 0 || (strict && self.warning_count() > 0)
    }
}

/// Main entry point for running `valint` checks and catalog fixes against a project.
pub struct ValintEngine {
    /// Resolved project root directory against which relative paths are evaluated.
    pub root: PathBuf,
    /// Path to the loaded `.valintconfig` file, if discovered or provided explicitly.
    pub config_path: Option<PathBuf>,
    /// Parsed configuration controlling enabled checkers, paths, and rule severities.
    pub config: Config,
}

impl ValintEngine {
    /// Creates an engine by discovering or loading a configuration file from `root`.
    ///
    /// When `explicit_config` is `Some`, that file is loaded directly instead of
    /// searching upward from `root` for [`CONFIG_FILE_NAME`].
    pub fn from_root(root: &Path, explicit_config: Option<&Path>) -> Result<Self, String> {
        let (config, config_path, resolved_root) = Config::discover(root, explicit_config)?;
        Ok(Self {
            root: resolved_root,
            config_path,
            config,
        })
    }

    /// Creates an engine directly from a project root and an in-memory [`Config`].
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

    fn discover_paths(&self, opts: &CheckOptions) -> Vec<PathBuf> {
        let dirs = self.collect_all_dirs(opts);
        let exclude = compile_globs(&self.config.project.exclude);
        discover_swift_files(&self.root, &dirs, &exclude)
    }

    fn sort_diagnostics(diagnostics: &mut [Diagnostic]) {
        diagnostics.sort_by(|a, b| {
            a.path
                .cmp(&b.path)
                .then_with(|| a.line.cmp(&b.line))
                .then_with(|| a.col.cmp(&b.col))
                .then_with(|| a.rule.cmp(&b.rule))
        });
    }

    /// Runs all enabled lint categories according to `opts` and returns a [`CheckReport`].
    ///
    /// Files are read, lexed, checked across all enabled categories, and immediately
    /// dropped in a single streaming Rayon pass to keep peak memory low. Diagnostics
    /// in the returned report are sorted deterministically by file path, line, column,
    /// and rule ID.
    pub fn check(&self, opts: &CheckOptions) -> CheckReport {
        let start = Instant::now();
        let discovered = self.discover_paths(opts);

        let run_i18n = opts.includes(Category::I18n);
        let run_design = opts.includes(Category::Design);
        let run_strings = opts.includes(Category::Strings);
        let run_logs = opts.includes(Category::Logs);
        let run_swift = opts.includes(Category::Swift);
        let run_numbers = opts.includes(Category::Numbers);
        let run_tests = opts.includes(Category::Tests);
        let run_a11y = opts.includes(Category::A11y);
        let run_spec = opts.includes(Category::Spec);

        // Load catalog keys and catalog-only i18n checks once upfront so read-only
        // lookup structures are shared across Rayon worker threads.
        let catalog_state = if run_i18n || run_strings || run_a11y {
            Some(checkers::i18n::CatalogState::load(
                &self.root,
                &self.config,
                run_i18n,
            ))
        } else {
            None
        };
        let empty_keys = HashSet::new();
        let catalog_keys = catalog_state
            .as_ref()
            .map(|s| &s.catalog_keys)
            .unwrap_or(&empty_keys);

        let design_ctx = if run_design {
            checkers::design::DesignContext::new(&self.config)
        } else {
            None
        };
        let strings_ctx = if run_strings {
            checkers::strings::StringsContext::new(&self.config, catalog_keys)
        } else {
            None
        };
        let logs_ctx = if run_logs {
            checkers::logs::LogsContext::new(&self.config)
        } else {
            None
        };
        let swift_ctx = if run_swift {
            checkers::swift::SwiftContext::new(&self.config)
        } else {
            None
        };
        let numbers_ctx = if run_numbers {
            checkers::numbers::NumbersContext::new(&self.config)
        } else {
            None
        };
        let tests_ctx = if run_tests {
            checkers::tests::TestsContext::new(&self.config)
        } else {
            None
        };
        let a11y_ctx = if run_a11y {
            checkers::a11y::A11yContext::new(&self.config, catalog_keys)
        } else {
            None
        };

        let src_globs = catalog_state
            .as_ref()
            .filter(|s| s.needs_source_scan())
            .map(|_| compile_globs(&self.config.project.sources));

        let files_scanned = AtomicUsize::new(0);

        let mut diagnostics: Vec<Diagnostic> = discovered
            .par_iter()
            .fold(Vec::new, |mut acc, path| {
                let Ok(file) = SwiftFile::load(
                    path,
                    &self.root,
                    &self.config.project.ignore_aliases,
                    &self.config.project.forbidden_ignores,
                ) else {
                    return acc;
                };
                files_scanned.fetch_add(1, Ordering::Relaxed);

                if let (Some(ref state), Some(ref sglobs)) = (&catalog_state, &src_globs) {
                    if file_matches_dir_or_glob(
                        &file.rel_path,
                        &self.config.project.sources,
                        sglobs,
                    ) {
                        state.record_file_references(&file);
                    }
                }

                if let Some(ref ctx) = design_ctx {
                    ctx.check_file(&file, &mut acc);
                }
                if let Some(ref ctx) = strings_ctx {
                    ctx.check_file(&file, &mut acc);
                }
                if let Some(ref ctx) = logs_ctx {
                    ctx.check_file(&file, &mut acc);
                }
                if let Some(ref ctx) = swift_ctx {
                    ctx.check_file(&file, &mut acc);
                }
                if let Some(ref ctx) = numbers_ctx {
                    ctx.check_file(&file, &mut acc);
                }
                if let Some(ref ctx) = tests_ctx {
                    ctx.check_file(&file, &mut acc);
                }
                if let Some(ref ctx) = a11y_ctx {
                    ctx.check_file(&file, &mut acc);
                }

                acc
            })
            .reduce(Vec::new, |mut a, b| {
                a.extend(b);
                a
            });

        if let Some(state) = catalog_state {
            if run_i18n {
                diagnostics.extend(state.finish());
            }
        }
        if run_spec {
            diagnostics.extend(checkers::spec::check(&self.root, &self.config));
        }

        Self::sort_diagnostics(&mut diagnostics);

        CheckReport {
            diagnostics,
            files_scanned: files_scanned.load(Ordering::Relaxed),
            elapsed: start.elapsed(),
        }
    }

    /// Runs all enabled per-file lint categories on an in-memory Swift source buffer.
    ///
    /// Useful for `--stdin` workflows, editors, and language-server integrations where
    /// the file content is already available in memory. Project-wide categories (`i18n`
    /// catalog validation and `spec` validation) are skipped, though `.xcstrings`
    /// catalog keys are still loaded when `strings` or `a11y` checks run.
    pub fn check_source(&self, path: &Path, content: String, opts: &CheckOptions) -> CheckReport {
        let start = Instant::now();
        let rel_path = rel_string(path, &self.root);
        let file = SwiftFile::from_source(
            path.to_path_buf(),
            rel_path,
            content,
            &self.config.project.ignore_aliases,
            &self.config.project.forbidden_ignores,
        );

        let run_strings = opts.includes(Category::Strings);
        let run_a11y = opts.includes(Category::A11y);
        let catalog_keys = if run_strings || run_a11y {
            checkers::i18n::load_catalog_keys(&self.root, &self.config)
        } else {
            HashSet::new()
        };

        let mut diagnostics = Vec::new();
        if opts.includes(Category::Design) {
            if let Some(ctx) = checkers::design::DesignContext::new(&self.config) {
                ctx.check_file(&file, &mut diagnostics);
            }
        }
        if run_strings {
            if let Some(ctx) = checkers::strings::StringsContext::new(&self.config, &catalog_keys) {
                ctx.check_file(&file, &mut diagnostics);
            }
        }
        if opts.includes(Category::Logs) {
            if let Some(ctx) = checkers::logs::LogsContext::new(&self.config) {
                ctx.check_file(&file, &mut diagnostics);
            }
        }
        if opts.includes(Category::Swift) {
            if let Some(ctx) = checkers::swift::SwiftContext::new(&self.config) {
                ctx.check_file(&file, &mut diagnostics);
            }
        }
        if opts.includes(Category::Numbers) {
            if let Some(ctx) = checkers::numbers::NumbersContext::new(&self.config) {
                ctx.check_file(&file, &mut diagnostics);
            }
        }
        if opts.includes(Category::Tests) {
            if let Some(ctx) = checkers::tests::TestsContext::new(&self.config) {
                ctx.check_file(&file, &mut diagnostics);
            }
        }
        if run_a11y {
            if let Some(ctx) = checkers::a11y::A11yContext::new(&self.config, &catalog_keys) {
                ctx.check_file(&file, &mut diagnostics);
            }
        }

        Self::sort_diagnostics(&mut diagnostics);

        CheckReport {
            diagnostics,
            files_scanned: 1,
            elapsed: start.elapsed(),
        }
    }

    /// Applies automatic fixes to configured `.xcstrings` localization catalogs.
    ///
    /// Returns per-catalog [`FixStats`] summarizing removed comments, removed
    /// stale entries, and synchronized twin keys.
    pub fn fix(&self) -> Result<Vec<FixStats>, String> {
        let discovered = self.discover_paths(&CheckOptions::default());
        let src_globs = compile_globs(&self.config.project.sources);
        let src_paths: Vec<PathBuf> = discovered
            .into_iter()
            .filter(|p| {
                let rel = rel_string(p, &self.root);
                file_matches_dir_or_glob(&rel, &self.config.project.sources, &src_globs)
            })
            .collect();
        checkers::i18n::fix_catalogs_streaming(&self.root, &self.config, &src_paths)
    }
}
