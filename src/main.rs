mod config_cli;
mod init;

use clap::{Args, Parser, Subcommand};
use config_cli::ConfigAction;
use console::style;
use std::collections::HashSet;
use std::io::IsTerminal;
use std::path::PathBuf;
use std::process::ExitCode;
use valint::config::{validate_config, CONFIG_FILE_NAME};
use valint::diagnostic::{Category, RuleMeta, Severity, ALL_RULES};
use valint::format::{format_diagnostics, OutputFormat};
use valint::{CheckOptions, ValintEngine};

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

    /// Output format: cli | xcode | json | github | summary
    #[arg(long, default_value = "cli")]
    format: String,

    /// Treat warnings as errors
    #[arg(long)]
    strict: bool,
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

fn run_check(run: RunArgs, only: Option<HashSet<Category>>, skip: HashSet<Category>) -> ExitCode {
    let format = match OutputFormat::parse(&run.format) {
        Some(f) => f,
        None => {
            eprintln!(
                "error: unknown format `{}` (valid: cli, xcode, json, github, summary)",
                run.format
            );
            return ExitCode::from(2);
        }
    };

    let engine = match ValintEngine::from_root(&run.root, run.config.as_deref()) {
        Ok(e) => e,
        Err(err) => {
            eprintln!("error: {}", err);
            return ExitCode::from(2);
        }
    };

    let strict = run.strict || engine.config.project.strict;
    let opts = CheckOptions {
        only,
        skip,
        extra_paths: run.paths,
        strict,
    };

    let report = engine.check(&opts);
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
