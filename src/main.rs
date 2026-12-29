mod config_cli;
mod init;

use clap::{Args, Parser, Subcommand};
use config_cli::ConfigAction;
use console::style;
use std::collections::HashSet;
use std::fs;
use std::io::{IsTerminal, Read};
use std::path::{Component, Path, PathBuf};
use std::process::ExitCode;
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use valint::baseline::Baseline;
use valint::cache::{check_with_cache, CACHE_FILE_NAME};
use valint::config::{validate_config, CONFIG_FILE_NAME};
use valint::diagnostic::{Category, RuleMeta, Severity, ALL_RULES};
use valint::format::{format_diagnostics, OutputFormat};
use valint::git_diff::{git_changed_swift_files, xcode_script_input_files};
use valint::{CheckOptions, CheckReport, ValintEngine};

fn use_color() -> bool {
    std::env::var_os("NO_COLOR").is_none() && std::io::stdout().is_terminal()
}

#[derive(Parser)]
#[command(
    name = "valint",
    version,
    about = "Fast, configurable multi-category Swift & Xcode linter"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Args, Clone)]
struct RunArgs {
    /// Specific files or directories to lint (overrides config paths)
    paths: Vec<String>,

    /// Project root directory
    #[arg(long, default_value = ".")]
    root: PathBuf,

    /// Explicit path to .valintconfig
    #[arg(long)]
    config: Option<PathBuf>,

    /// Output format: cli | xcode | json | github | summary | sarif
    #[arg(long, default_value = "cli")]
    format: String,

    /// Treat warnings as errors
    #[arg(long)]
    strict: bool,

    /// Filter out diagnostics recorded in this baseline JSON file
    #[arg(long)]
    baseline: Option<PathBuf>,

    /// Write current diagnostics to a baseline JSON file and exit 0
    #[arg(long)]
    write_baseline: Option<PathBuf>,

    /// Enable incremental disk cache at <root>/.valintcache
    #[arg(long)]
    cache: bool,

    /// Explicit path to incremental disk cache file (implies --cache)
    #[arg(long)]
    cache_path: Option<PathBuf>,

    /// Lint only git-modified and untracked Swift files
    #[arg(long)]
    changed: bool,

    /// Lint only Swift files changed since a git ref (e.g. origin/main)
    #[arg(long)]
    since: Option<String>,

    /// Read Swift input paths from Xcode SCRIPT_INPUT_FILE_* environment variables
    #[arg(long)]
    use_script_input_files: bool,

    /// Number of worker threads for Rayon parallel scanning
    #[arg(long)]
    jobs: Option<usize>,

    /// Read Swift source code from stdin
    #[arg(long)]
    stdin: bool,

    /// Virtual filename relative to root when using --stdin (default: stdin.swift)
    #[arg(long)]
    stdin_filename: Option<String>,
}

#[derive(Subcommand)]
enum Commands {
    /// Run all enabled lint categories (or filter with --only / --skip)
    Check {
        #[command(flatten)]
        run: RunArgs,

        /// Comma-separated categories to run (design,i18n,strings,logs,swift,numbers,tests,a11y,spec)
        #[arg(long)]
        only: Option<String>,

        /// Comma-separated categories to skip
        #[arg(long)]
        skip: Option<String>,
    },
    /// Check design tokens (spacing, padding, cornerRadius, tint band, colors)
    Design(RunArgs),
    /// Check localization catalogs (.xcstrings) or auto-fix them
    I18n {
        #[command(flatten)]
        run: RunArgs,

        /// Auto-fix stale markers, auto comments, and %@ twins
        #[arg(long)]
        fix: bool,
    },
    /// Check hardcoded UI strings, verbatim literals, and comment language
    Strings(RunArgs),
    /// Check logging hygiene (raw print, language, sensitive values, empty logs)
    Logs(RunArgs),
    /// Check Swift & SwiftUI best practices (safety, concurrency, complexity)
    Swift(RunArgs),
    /// Check unexplained magic numbers
    Numbers(RunArgs),
    /// Check test quality (empty tests, missing assertions, sleeps, skipped tests)
    Tests(RunArgs),
    /// Check accessibility heuristics (a11y labels, charts, sensitive values, Dynamic Type)
    A11y(RunArgs),
    /// Validate XcodeGen spec & bundle resources
    Spec(RunArgs),
    /// Auto-fix localization catalogs (stale markers, auto comments, %@ twins)
    Fix {
        #[arg(long, default_value = ".")]
        root: PathBuf,

        #[arg(long)]
        config: Option<PathBuf>,
    },
    /// Generate a .valintconfig via interactive wizard (or --yes for defaults)
    Init {
        /// Project root directory
        #[arg(long, default_value = ".")]
        root: PathBuf,

        /// Overwrite existing .valintconfig without prompting
        #[arg(long)]
        force: bool,

        /// Non-interactive mode using auto-detected defaults and preset
        #[arg(short = 'y', long)]
        yes: bool,

        /// Configuration preset: standard | strict | package | minimal
        #[arg(long)]
        preset: Option<String>,
    },
    /// Inspect, edit, or get recommendations for .valintconfig
    Config {
        /// Project root directory
        #[arg(long, default_value = ".")]
        root: PathBuf,

        /// Explicit path to .valintconfig
        #[arg(long)]
        config: Option<PathBuf>,

        #[command(subcommand)]
        action: Option<ConfigAction>,
    },
    /// List all available rules and default severities
    Rules {
        #[arg(long)]
        category: Option<String>,

        #[arg(long, default_value = "cli")]
        format: String,
    },
    /// Validate .valintconfig and check referenced paths and regexes
    Doctor {
        #[arg(long, default_value = ".")]
        root: PathBuf,

        #[arg(long)]
        config: Option<PathBuf>,
    },
}

fn parse_categories(raw: &str) -> Result<HashSet<Category>, String> {
    let mut set = HashSet::new();
    for part in raw.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let cat = Category::parse(trimmed)
            .ok_or_else(|| format!("unknown category `{}` (valid: design, i18n, strings, logs, swift, numbers, tests, a11y, spec)", trimmed))?;
        set.insert(cat);
    }
    Ok(set)
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn sanitize_stdin_filename(raw: &str) -> Result<String, String> {
    let normalized = raw.replace('\\', "/");
    let mut parts = Vec::new();
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::Normal(seg) => parts.push(seg.to_string_lossy().to_string()),
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
            Component::ParentDir => {
                return Err(format!(
                    "invalid --stdin-filename `{}`: parent directory traversal is not allowed",
                    raw
                ));
            }
        }
    }
    if parts.is_empty() {
        Ok("stdin.swift".to_string())
    } else {
        Ok(parts.join("/"))
    }
}

fn dedup_paths(paths: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for p in paths {
        if seen.insert(p.clone()) {
            out.push(p);
        }
    }
    out
}

fn run_check(run: RunArgs, only: Option<HashSet<Category>>, skip: HashSet<Category>) -> ExitCode {
    let format = match OutputFormat::parse(&run.format) {
        Some(f) => f,
        None => {
            eprintln!(
                "error: unknown format `{}` (valid: cli, xcode, json, github, summary, sarif)",
                run.format
            );
            return ExitCode::from(2);
        }
    };

    if let Some(jobs) = run.jobs {
        if jobs == 0 {
            eprintln!("error: --jobs must be at least 1");
            return ExitCode::from(2);
        }
        let _ = rayon::ThreadPoolBuilder::new()
            .num_threads(jobs)
            .build_global();
    }

    let engine = match ValintEngine::from_root(&run.root, run.config.as_deref()) {
        Ok(e) => e,
        Err(err) => {
            eprintln!("error: {}", err);
            return ExitCode::from(2);
        }
    };

    let strict = run.strict || engine.config.project.strict;

    let mut report = if run.stdin {
        // NOTE: can use ValintEngine::check_source after integration
        let mut source = String::new();
        if let Err(err) = std::io::stdin().read_to_string(&mut source) {
            eprintln!("error: failed to read stdin: {}", err);
            return ExitCode::from(1);
        }
        let rel_name =
            match sanitize_stdin_filename(run.stdin_filename.as_deref().unwrap_or("stdin.swift")) {
                Ok(name) => name,
                Err(err) => {
                    eprintln!("error: {}", err);
                    return ExitCode::from(2);
                }
            };
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos();
        let tmp_root =
            std::env::temp_dir().join(format!("valint-stdin-{}-{}", std::process::id(), stamp));
        let target_path = tmp_root.join(&rel_name);
        if let Some(parent) = target_path.parent() {
            if let Err(err) = fs::create_dir_all(parent) {
                eprintln!("error: failed to create temp directory: {}", err);
                return ExitCode::from(1);
            }
        }
        let _guard = TempDirGuard(tmp_root.clone());
        if let Err(err) = fs::write(&target_path, source) {
            eprintln!("error: failed to write temp stdin file: {}", err);
            return ExitCode::from(1);
        }
        let mut stdin_cfg = engine.config.clone();
        if run.stdin_filename.is_none() {
            stdin_cfg.project.sources = vec![".".to_string()];
            stdin_cfg.design.paths.clear();
            stdin_cfg.design.tint_only_paths.clear();
            stdin_cfg.design.system_colors_paths.clear();
            stdin_cfg.strings.ui_paths.clear();
            stdin_cfg.strings.comment_paths.clear();
            stdin_cfg.logs.paths.clear();
            stdin_cfg.swift.paths.clear();
            stdin_cfg.numbers.paths.clear();
            stdin_cfg.a11y.paths.clear();
        }
        let stdin_engine = ValintEngine::from_config(tmp_root.clone(), stdin_cfg);
        let opts = CheckOptions {
            only,
            skip,
            extra_paths: vec![rel_name.clone()],
            strict,
        };
        let mut rep = stdin_engine.check(&opts);
        let mapped_path = engine.root.join(&rel_name);
        for d in &mut rep.diagnostics {
            if d.path == target_path || d.path.starts_with(&tmp_root) {
                let rel = d.path.strip_prefix(&tmp_root).unwrap_or(&d.path);
                d.path = engine.root.join(rel);
            } else if d.path == Path::new(&rel_name) {
                d.path = mapped_path.clone();
            }
        }
        rep
    } else {
        let start = Instant::now();
        let mut extra_paths = run.paths;
        let filtered_by_env = run.changed || run.since.is_some() || run.use_script_input_files;

        if run.changed {
            match git_changed_swift_files(&engine.root, None) {
                Ok(changed) => extra_paths.extend(changed),
                Err(err) => {
                    eprintln!("error: {}", err);
                    return ExitCode::from(2);
                }
            }
        }

        if let Some(ref git_ref) = run.since {
            match git_changed_swift_files(&engine.root, Some(git_ref)) {
                Ok(changed) => extra_paths.extend(changed),
                Err(err) => {
                    eprintln!("error: {}", err);
                    return ExitCode::from(2);
                }
            }
        }

        if run.use_script_input_files {
            extra_paths.extend(xcode_script_input_files(&engine.root));
        }

        let extra_paths = dedup_paths(extra_paths);

        if filtered_by_env && extra_paths.is_empty() {
            CheckReport {
                diagnostics: Vec::new(),
                files_scanned: 0,
                elapsed: start.elapsed(),
            }
        } else {
            let opts = CheckOptions {
                only,
                skip,
                extra_paths,
                strict,
            };
            let cache_path = run
                .cache_path
                .clone()
                .or_else(|| run.cache.then(|| engine.root.join(CACHE_FILE_NAME)));
            if let Some(cp) = cache_path {
                match check_with_cache(&engine, &opts, &cp) {
                    Ok((rep, _stats)) => rep,
                    Err(err) => {
                        eprintln!("error: {}", err);
                        return ExitCode::from(1);
                    }
                }
            } else {
                engine.check(&opts)
            }
        }
    };

    if let Some(baseline_out) = run.write_baseline {
        let baseline = Baseline::from_diagnostics(&engine.root, &report.diagnostics);
        if let Err(err) = baseline.save(&baseline_out) {
            eprintln!("error: {}", err);
            return ExitCode::from(1);
        }
        eprintln!(
            "valint: wrote baseline ({} entries) to {}",
            baseline.total_count(),
            baseline_out.display()
        );
        return ExitCode::SUCCESS;
    }

    if let Some(baseline_in) = run.baseline {
        let baseline = match Baseline::load(&baseline_in) {
            Ok(b) => b,
            Err(err) => {
                eprintln!("error: {}", err);
                return ExitCode::from(2);
            }
        };
        let (remaining, suppressed) = baseline.filter(&engine.root, &report.diagnostics);
        report.diagnostics = remaining;
        if suppressed > 0 && matches!(format, OutputFormat::Cli | OutputFormat::Summary) {
            eprintln!("valint: suppressed {} baselined diagnostic(s)", suppressed);
        }
    }

    let rendered = format_diagnostics(
        &report.diagnostics,
        format,
        &engine.root,
        report.files_scanned,
        report.elapsed,
    );
    print!("{}", rendered);

    // Xcode build phase should always exit 0 to report inline diagnostics cleanly
    if format == OutputFormat::Xcode {
        return ExitCode::SUCCESS;
    }

    if report.has_failure(strict) {
        ExitCode::from(1)
    } else {
        ExitCode::SUCCESS
    }
}

fn run_fix(root: PathBuf, config: Option<PathBuf>) -> ExitCode {
    let engine = match ValintEngine::from_root(&root, config.as_deref()) {
        Ok(e) => e,
        Err(err) => {
            eprintln!("error: {}", err);
            return ExitCode::from(2);
        }
    };

    match engine.fix() {
        Ok(stats) => {
            if stats.is_empty() {
                println!("valint fix: no catalogs configured");
            }
            for s in stats {
                println!(
                    "{}: removed {} comments, {} stale markers, synced {} %@ twins",
                    s.path, s.removed_comments, s.removed_stale, s.synced_twins
                );
            }
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("error: {}", err);
            ExitCode::from(1)
        }
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    match cli.command {
        Commands::Check { run, only, skip } => {
            let only_set = match only {
                Some(raw) => match parse_categories(&raw) {
                    Ok(s) => Some(s),
                    Err(e) => {
                        eprintln!("error: {}", e);
                        return ExitCode::from(2);
                    }
                },
                None => None,
            };
            let skip_set = match skip {
                Some(raw) => match parse_categories(&raw) {
                    Ok(s) => s,
                    Err(e) => {
                        eprintln!("error: {}", e);
                        return ExitCode::from(2);
                    }
                },
                None => HashSet::new(),
            };
            run_check(run, only_set, skip_set)
        }
        Commands::Design(run) => run_check(run, Some([Category::Design].into()), HashSet::new()),
        Commands::I18n { run, fix } => {
            if fix {
                run_fix(run.root, run.config)
            } else {
                run_check(run, Some([Category::I18n].into()), HashSet::new())
            }
        }
        Commands::Strings(run) => run_check(run, Some([Category::Strings].into()), HashSet::new()),
        Commands::Logs(run) => run_check(run, Some([Category::Logs].into()), HashSet::new()),
        Commands::Swift(run) => run_check(run, Some([Category::Swift].into()), HashSet::new()),
        Commands::Numbers(run) => run_check(run, Some([Category::Numbers].into()), HashSet::new()),
        Commands::Tests(run) => run_check(run, Some([Category::Tests].into()), HashSet::new()),
        Commands::A11y(run) => run_check(run, Some([Category::A11y].into()), HashSet::new()),
        Commands::Spec(run) => run_check(run, Some([Category::Spec].into()), HashSet::new()),
        Commands::Fix { root, config } => run_fix(root, config),
        Commands::Init {
            root,
            force,
            yes,
            preset,
        } => init::run_init(&root, force, yes, preset.as_deref()),
        Commands::Config {
            root,
            config,
            action,
        } => config_cli::run_config(&root, config.as_deref(), action),
        Commands::Rules { category, format } => {
            let cat_filter = match category {
                Some(ref s) => match Category::parse(s) {
                    Some(c) => Some(c),
                    None => {
                        eprintln!("error: unknown category `{}`", s);
                        return ExitCode::from(2);
                    }
                },
                None => None,
            };
            let rules: Vec<&RuleMeta> = ALL_RULES
                .iter()
                .filter(|r| cat_filter.is_none_or(|c| r.category == c))
                .collect();
            if format.eq_ignore_ascii_case("json") {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&rules).unwrap_or_else(|_| "[]".to_string())
                );
            } else {
                let color = use_color();
                let mut categories_shown = 0usize;
                for cat in Category::ALL {
                    let group: Vec<&&RuleMeta> =
                        rules.iter().filter(|r| r.category == *cat).collect();
                    if group.is_empty() {
                        continue;
                    }
                    if categories_shown > 0 {
                        println!();
                    }
                    categories_shown += 1;
                    let header = format!(
                        "{} ({} rule{})",
                        cat.as_str(),
                        group.len(),
                        if group.len() == 1 { "" } else { "s" }
                    );
                    if color {
                        println!("{}", style(header).bold().underlined());
                    } else {
                        println!("{}", header);
                    }
                    for r in group {
                        let sev_raw = format!("{:<7}", r.default_severity.as_str());
                        let sev = if color {
                            match r.default_severity {
                                Severity::Error => style(sev_raw).red().bold().to_string(),
                                Severity::Warning => style(sev_raw).yellow().to_string(),
                                Severity::Info => style(sev_raw).cyan().to_string(),
                                Severity::Off => style(sev_raw).dim().to_string(),
                            }
                        } else {
                            sev_raw
                        };
                        let id = format!("{:<38}", r.id);
                        if color {
                            println!("  {} {} {}", id, sev, style(r.description).dim());
                        } else {
                            println!("  {} {} {}", id, sev, r.description);
                        }
                    }
                }
                let footer = format!(
                    "\n{} rule{} across {} categor{}",
                    rules.len(),
                    if rules.len() == 1 { "" } else { "s" },
                    categories_shown,
                    if categories_shown == 1 { "y" } else { "ies" }
                );
                if color {
                    println!("{}", style(footer).dim());
                } else {
                    println!("{}", footer);
                }
            }
            ExitCode::SUCCESS
        }
        Commands::Doctor { root, config } => {
            let is_tty = std::io::stdout().is_terminal();
            let color = use_color();
            let engine = match ValintEngine::from_root(&root, config.as_deref()) {
                Ok(e) => e,
                Err(err) => {
                    eprintln!("error: {}", err);
                    return ExitCode::from(2);
                }
            };
            match engine.config_path {
                Some(ref p) => println!("config: {}", p.display()),
                None => println!("config: (defaults — no {} found)", CONFIG_FILE_NAME),
            }
            println!("root:   {}", engine.root.display());
            let issues = validate_config(&engine.root, &engine.config);
            if issues.is_empty() {
                if is_tty {
                    let icon = if color {
                        style("✓").green().bold().to_string()
                    } else {
                        "✓".to_string()
                    };
                    println!("{} doctor: ok", icon);
                } else {
                    println!("doctor: ok");
                }
                return ExitCode::SUCCESS;
            }
            let mut has_error = false;
            for issue in &issues {
                let tag = if is_tty {
                    match (color, issue.severity) {
                        (true, Severity::Error) => style("✗").red().bold().to_string(),
                        (true, Severity::Warning) => style("!").yellow().bold().to_string(),
                        (true, Severity::Info) => style("i").cyan().bold().to_string(),
                        (true, Severity::Off) => style("-").dim().to_string(),
                        (false, Severity::Error) => "✗".to_string(),
                        (false, Severity::Warning) => "!".to_string(),
                        (false, Severity::Info) => "i".to_string(),
                        (false, Severity::Off) => "-".to_string(),
                    }
                } else {
                    issue.severity.cli_tag().to_string()
                };
                println!("{} {}", tag, issue.message);
                if issue.severity == Severity::Error {
                    has_error = true;
                }
            }
            if has_error {
                ExitCode::from(1)
            } else {
                ExitCode::SUCCESS
            }
        }
    }
}
