use clap::Subcommand;
use cliclack::{confirm, input, intro, log, multiselect, note, outro, outro_cancel, select};
use console::style;
use serde::Serialize;
use std::fs;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use valint::config::{validate_config, Config, CONFIG_FILE_NAME};
use valint::config_ops::{
    apply_recommendations, get_config_key, parse_severity, recommend_config, set_category_enabled,
    set_config_key, set_rule_severity, unset_config_key, Recommendation, RecommendationImpact,
};
use valint::diagnostic::{Category, Severity, ALL_RULES};

#[derive(Subcommand)]
pub enum ConfigAction {
    /// Display the active configuration summary, raw TOML, or JSON
    Show {
        /// Output format: cli | toml | json
        #[arg(long, default_value = "cli")]
        format: String,
    },
    /// Read the effective value of a configuration key
    Get {
        /// Dotted key name (e.g. swift.max_file_lines or rules.swift/any-view)
        key: String,
    },
    /// Update a configuration key (preserving comments and formatting)
    Set {
        /// Dotted key name (e.g. project.strict or swift.max_file_lines)
        key: String,
        /// New value (CSV or JSON array for lists, `none` to clear optional keys)
        value: String,
    },
    /// Remove a configuration key or [rules] override
    Unset {
        /// Dotted key name
        key: String,
    },
    /// Set or reset a rule/category severity under [rules]
    Rule {
        /// Rule ID (e.g. swift/any-view) or category name (e.g. numbers)
        target: String,
        /// Severity: error | warn | info | off | reset
        severity: String,
    },
    /// Enable one or more lint categories
    Enable {
        /// Category names (space- or comma-separated)
        #[arg(required = true)]
        categories: Vec<String>,
    },
    /// Disable one or more lint categories
    Disable {
        /// Category names (space- or comma-separated)
        #[arg(required = true)]
        categories: Vec<String>,
    },
    /// Inspect and optionally apply smart configuration recommendations
    Recommend {
        /// Apply recommendations to .valintconfig
        #[arg(long)]
        apply: bool,
        /// Apply all recommendations without prompting
        #[arg(short = 'y', long)]
        yes: bool,
        /// Output format: cli | json
        #[arg(long, default_value = "cli")]
        format: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MenuAction {
    Recommendations,
    Categories,
    Rules,
    Project,
    Tune,
    SaveAndExit,
    Exit,
    Discard,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RuleChoice {
    Set(Severity),
    Reset,
    Cancel,
}

#[derive(Serialize)]
struct ShowJson<'a> {
    config_path: Option<String>,
    root: String,
    config: &'a Config,
    recommendations_count: usize,
}

fn use_color() -> bool {
    std::env::var_os("NO_COLOR").is_none() && io::stdout().is_terminal()
}

fn configure_colors() {
    let enabled = use_color();
    console::set_colors_enabled(enabled);
    console::set_colors_enabled_stderr(
        std::env::var_os("NO_COLOR").is_none() && io::stderr().is_terminal(),
    );
}

fn is_cancelled(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::Interrupted
}

fn handle_prompt_err(err: io::Error) -> ExitCode {
    if is_cancelled(&err) {
        let _ = outro_cancel("Cancelled — no changes were saved.");
        ExitCode::from(130)
    } else {
        eprintln!("error: interactive prompt failed: {}", err);
        ExitCode::from(1)
    }
}

fn load_config(
    root: &Path,
    explicit: Option<&Path>,
) -> Result<(Config, Option<PathBuf>, PathBuf), String> {
    Config::discover(root, explicit)
}

fn require_config_file(
    root: &Path,
    explicit: Option<&Path>,
) -> Result<(PathBuf, PathBuf, String, Config), ExitCode> {
    let (config, config_path, resolved_root) = match load_config(root, explicit) {
        Ok(res) => res,
        Err(err) => {
            eprintln!("error: {}", err);
            return Err(ExitCode::from(2));
        }
    };
    let Some(path) = config_path else {
        eprintln!(
            "error: no {} found in {} (run `valint init` first)",
            CONFIG_FILE_NAME,
            resolved_root.display()
        );
        return Err(ExitCode::from(1));
    };
    let text = match fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("error: failed to read {}: {}", path.display(), e);
            return Err(ExitCode::from(1));
        }
    };
    Ok((path, resolved_root, text, config))
}

fn print_doctor_summary(root: &Path, config: &Config) {
    let color = use_color();
    let is_tty = io::stdout().is_terminal();
    let issues = validate_config(root, config);
    if issues.is_empty() {
        if is_tty {
            let icon = if color {
                style("✓").green().bold().to_string()
            } else {
                "✓".to_string()
            };
            println!("{} doctor: ok", icon);
        }
        return;
    }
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
        println!("{} doctor: {}", tag, issue.message);
    }
}

fn write_and_validate(path: &Path, root: &Path, updated: &str) -> Result<Config, ExitCode> {
    let cfg: Config = match toml::from_str(updated) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: invalid resulting config: {}", e);
            return Err(ExitCode::from(2));
        }
    };
    if let Err(e) = fs::write(path, updated) {
        eprintln!("error: failed to write {}: {}", path.display(), e);
        return Err(ExitCode::from(1));
    }
    let _ = root;
    Ok(cfg)
}

fn parse_category_args(raw: &[String]) -> Result<Vec<Category>, String> {
    let mut cats = Vec::new();
    for arg in raw {
        for part in arg.split(',') {
            let trimmed = part.trim();
            if trimmed.is_empty() {
                continue;
            }
            let cat = Category::parse(trimmed).ok_or_else(|| {
                format!(
                    "unknown category `{}` (valid: design, i18n, strings, logs, swift, numbers, tests, a11y, spec)",
                    trimmed
                )
            })?;
            if !cats.contains(&cat) {
                cats.push(cat);
            }
        }
    }
    if cats.is_empty() {
        return Err("please specify at least one category".to_string());
    }
    Ok(cats)
}

fn format_overview(
    config_path: Option<&Path>,
    root: &Path,
    config: &Config,
    recs: usize,
) -> String {
    let enabled: Vec<&str> = Category::ALL
        .iter()
        .copied()
        .filter(|c| config.is_category_enabled(*c))
        .map(Category::as_str)
        .collect();
    let disabled: Vec<&str> = Category::ALL
        .iter()
        .copied()
        .filter(|c| !config.is_category_enabled(*c))
        .map(Category::as_str)
        .collect();

    let mut lines = Vec::new();
    match config_path {
        Some(p) => lines.push(format!("Config:      {}", p.display())),
        None => lines.push(format!(
            "Config:      (defaults — no {} found)",
            CONFIG_FILE_NAME
        )),
    }
    lines.push(format!("Root:        {}", root.display()));
    lines.push(format!("Strict:      {}", config.project.strict));
    lines.push(format!(
        "Sources:     {}",
        config.project.sources.join(", ")
    ));
    if !config.project.tests.is_empty() {
        lines.push(format!("Tests:       {}", config.project.tests.join(", ")));
    }
    if !config.i18n.catalogs.is_empty() {
        lines.push(format!(
            "Catalogs:    {} ({})",
            config.i18n.catalogs.len(),
            config.i18n.languages.join(", ")
        ));
    }
    lines.push(format!(
        "Enabled:     {}",
        if enabled.is_empty() {
            "(none)".to_string()
        } else {
            enabled.join(", ")
        }
    ));
    if !disabled.is_empty() {
        lines.push(format!("Disabled:    {}", disabled.join(", ")));
    }
    if !config.rules.is_empty() {
        lines.push(format!(
            "Overrides:   {} rule override(s)",
            config.rules.len()
        ));
    }
    lines.push(format!(
        "Tips:        {} recommendation{}",
        recs,
        if recs == 1 { "" } else { "s" }
    ));
    lines.join("\n")
}

fn render_show_cli(config_path: Option<&Path>, root: &Path, config: &Config, recs: usize) {
    let color = use_color();
    println!("{}", format_overview(config_path, root, config, recs));
    if !config.rules.is_empty() {
        println!();
        let header = "Rule overrides:";
        if color {
            println!("{}", style(header).bold());
        } else {
            println!("{}", header);
        }
        for (target, sev) in &config.rules {
            let sev_s = if color {
                match sev {
                    Severity::Error => style(sev.as_str()).red().bold().to_string(),
                    Severity::Warning => style(sev.as_str()).yellow().to_string(),
                    Severity::Info => style(sev.as_str()).cyan().to_string(),
                    Severity::Off => style(sev.as_str()).dim().to_string(),
                }
            } else {
                sev.as_str().to_string()
            };
            println!("  {:<38} {}", target, sev_s);
        }
    }
    if recs > 0 {
        let hint = format!(
            "\nRun `valint config recommend` to inspect {} suggestion{}.",
            recs,
            if recs == 1 { "" } else { "s" }
        );
        if color {
            println!("{}", style(hint).dim());
        } else {
            println!("{}", hint);
        }
    }
}

fn render_recommendations_cli(recs: &[Recommendation]) {
    let color = use_color();
    if recs.is_empty() {
        println!("valint config recommend: no recommendations — your configuration looks great.");
        return;
    }
    for rec in recs {
        let badge_raw = format!("[{}]", rec.impact.cli_badge());
        let badge = if color {
            match rec.impact {
                RecommendationImpact::High => style(badge_raw).red().bold().to_string(),
                RecommendationImpact::Medium => style(badge_raw).yellow().bold().to_string(),
                RecommendationImpact::Low => style(badge_raw).cyan().to_string(),
            }
        } else {
            badge_raw
        };
        if color {
            println!(
                "{} {} {}",
                badge,
                style(&rec.title).bold(),
                style(format!("({})", rec.id)).dim()
            );
        } else {
            println!("{} {} ({})", badge, rec.title, rec.id);
        }
        println!("       {}", rec.reason);
        for line in &rec.preview {
            if color {
                println!("       {}", style(format!("+ {}", line)).green());
            } else {
                println!("       + {}", line);
            }
        }
        println!();
    }
    let footer = format!(
        "{} recommendation{} found. Run `valint config recommend --apply` to apply interactively (or add `--yes`).",
        recs.len(),
        if recs.len() == 1 { "" } else { "s" }
    );
    if color {
        println!("{}", style(footer).dim());
    } else {
        println!("{}", footer);
    }
}

fn run_recommend(
    root: &Path,
    explicit: Option<&Path>,
    apply: bool,
    yes: bool,
    format: &str,
) -> ExitCode {
    if !apply {
        let (config, _config_path, resolved_root) = match load_config(root, explicit) {
            Ok(res) => res,
            Err(err) => {
                eprintln!("error: {}", err);
                return ExitCode::from(2);
            }
        };
        let recs = recommend_config(&resolved_root, &config);
        match format.trim().to_ascii_lowercase().as_str() {
            "json" => {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&recs).unwrap_or_else(|_| "[]".to_string())
                );
                return ExitCode::SUCCESS;
            }
            "cli" | "text" | "pretty" => {
                render_recommendations_cli(&recs);
                return ExitCode::SUCCESS;
            }
            other => {
                eprintln!("error: unknown format `{}` (valid: cli, json)", other);
                return ExitCode::from(2);
            }
        }
    }

    let (path, resolved_root, text, config) = match require_config_file(root, explicit) {
        Ok(res) => res,
        Err(code) => return code,
    };
    let recs = recommend_config(&resolved_root, &config);
    if recs.is_empty() {
        println!("valint config recommend: no recommendations to apply.");
        return ExitCode::SUCCESS;
    }

    let interactive = !yes && io::stdin().is_terminal() && io::stdout().is_terminal();
    let selected: Vec<Recommendation> = if interactive {
        configure_colors();
        let _ = ctrlc::set_handler(|| {});
        let defaults: Vec<usize> = recs
            .iter()
            .enumerate()
            .filter(|(_, r)| r.impact != RecommendationImpact::Low)
            .map(|(i, _)| i)
            .collect();
        let mut prompt = multiselect("Select recommendations to apply")
            .required(false)
            .initial_values(defaults);
        for (i, rec) in recs.iter().enumerate() {
            prompt = prompt.item(
                i,
                format!("[{}] {}", rec.impact.cli_badge(), rec.title),
                &rec.reason,
            );
        }
        let chosen = match prompt.interact() {
            Ok(v) => v,
            Err(e) => return handle_prompt_err(e),
        };
        if chosen.is_empty() {
            let _ = outro_cancel("No recommendations selected — nothing changed.");
            return ExitCode::SUCCESS;
        }
        chosen.into_iter().map(|i| recs[i].clone()).collect()
    } else {
        recs
    };

    let updated = match apply_recommendations(&text, &selected) {
        Ok(u) => u,
        Err(e) => {
            eprintln!("error: {}", e);
            return ExitCode::from(2);
        }
    };
    let new_cfg = match write_and_validate(&path, &resolved_root, &updated) {
        Ok(c) => c,
        Err(code) => return code,
    };
    println!(
        "applied {} recommendation{} to {}",
        selected.len(),
        if selected.len() == 1 { "" } else { "s" },
        path.display()
    );
    for rec in &selected {
        println!("  ✓ {}", rec.title);
    }
    print_doctor_summary(&resolved_root, &new_cfg);
    ExitCode::SUCCESS
}

/// Entrypoint for `valint config`.
pub fn run_config(root: &Path, explicit: Option<&Path>, action: Option<ConfigAction>) -> ExitCode {
    match action {
        Some(ConfigAction::Show { format }) => {
            let (config, config_path, resolved_root) = match load_config(root, explicit) {
                Ok(res) => res,
                Err(err) => {
                    eprintln!("error: {}", err);
                    return ExitCode::from(2);
                }
            };
            let recs = recommend_config(&resolved_root, &config);
            match format.trim().to_ascii_lowercase().as_str() {
                "cli" | "text" | "pretty" => {
                    render_show_cli(config_path.as_deref(), &resolved_root, &config, recs.len());
                    ExitCode::SUCCESS
                }
                "toml" => {
                    if let Some(ref p) = config_path {
                        match fs::read_to_string(p) {
                            Ok(t) => {
                                print!("{}", t);
                                ExitCode::SUCCESS
                            }
                            Err(e) => {
                                eprintln!("error: failed to read {}: {}", p.display(), e);
                                ExitCode::from(1)
                            }
                        }
                    } else {
                        match toml::to_string_pretty(&config) {
                            Ok(t) => {
                                print!("{}", t);
                                ExitCode::SUCCESS
                            }
                            Err(e) => {
                                eprintln!("error: failed to serialize config: {}", e);
                                ExitCode::from(1)
                            }
                        }
                    }
                }
                "json" => {
                    let payload = ShowJson {
                        config_path: config_path.map(|p| p.display().to_string()),
                        root: resolved_root.display().to_string(),
                        config: &config,
                        recommendations_count: recs.len(),
                    };
                    println!(
                        "{}",
                        serde_json::to_string_pretty(&payload).unwrap_or_else(|_| "{}".to_string())
                    );
                    ExitCode::SUCCESS
                }
                other => {
                    eprintln!("error: unknown format `{}` (valid: cli, toml, json)", other);
                    ExitCode::from(2)
                }
            }
        }
        Some(ConfigAction::Get { key }) => {
            let (config, _config_path, _resolved_root) = match load_config(root, explicit) {
                Ok(res) => res,
                Err(err) => {
                    eprintln!("error: {}", err);
                    return ExitCode::from(2);
                }
            };
            match get_config_key(&config, &key) {
                Ok(val) => {
                    println!("{}", val);
                    ExitCode::SUCCESS
                }
                Err(e) => {
                    eprintln!("error: {}", e);
                    ExitCode::from(2)
                }
            }
        }
        Some(ConfigAction::Set { key, value }) => {
            let (path, resolved_root, text, _config) = match require_config_file(root, explicit) {
                Ok(res) => res,
                Err(code) => return code,
            };
            let updated = match set_config_key(&text, &key, &value) {
                Ok(u) => u,
                Err(e) => {
                    eprintln!("error: {}", e);
                    return ExitCode::from(2);
                }
            };
            let new_cfg = match write_and_validate(&path, &resolved_root, &updated) {
                Ok(c) => c,
                Err(code) => return code,
            };
            let effective = get_config_key(&new_cfg, &key).unwrap_or(value);
            println!("updated {} = {}", key.trim(), effective);
            print_doctor_summary(&resolved_root, &new_cfg);
            ExitCode::SUCCESS
        }
        Some(ConfigAction::Unset { key }) => {
            let (path, resolved_root, text, _config) = match require_config_file(root, explicit) {
                Ok(res) => res,
                Err(code) => return code,
            };
            let updated = match unset_config_key(&text, &key) {
                Ok(u) => u,
                Err(e) => {
                    eprintln!("error: {}", e);
                    return ExitCode::from(2);
                }
            };
            let new_cfg = match write_and_validate(&path, &resolved_root, &updated) {
                Ok(c) => c,
                Err(code) => return code,
            };
            println!("unset {}", key.trim());
            print_doctor_summary(&resolved_root, &new_cfg);
            ExitCode::SUCCESS
        }
        Some(ConfigAction::Rule { target, severity }) => {
            let (path, resolved_root, text, _config) = match require_config_file(root, explicit) {
                Ok(res) => res,
                Err(code) => return code,
            };
            let sev_opt = if severity.trim().eq_ignore_ascii_case("reset") {
                None
            } else {
                match parse_severity(&severity) {
                    Ok(s) => Some(s),
                    Err(e) => {
                        eprintln!("error: {}", e);
                        return ExitCode::from(2);
                    }
                }
            };
            let updated = match set_rule_severity(&text, &target, sev_opt) {
                Ok(u) => u,
                Err(e) => {
                    eprintln!("error: {}", e);
                    return ExitCode::from(2);
                }
            };
            let new_cfg = match write_and_validate(&path, &resolved_root, &updated) {
                Ok(c) => c,
                Err(code) => return code,
            };
            match sev_opt {
                Some(s) => println!("set rules.\"{}\" = \"{}\"", target.trim(), s.as_str()),
                None => println!("reset rules.\"{}\" to default", target.trim()),
            }
            print_doctor_summary(&resolved_root, &new_cfg);
            ExitCode::SUCCESS
        }
        Some(ConfigAction::Enable { categories }) => {
            toggle_categories(root, explicit, &categories, true)
        }
        Some(ConfigAction::Disable { categories }) => {
            toggle_categories(root, explicit, &categories, false)
        }
        Some(ConfigAction::Recommend { apply, yes, format }) => {
            run_recommend(root, explicit, apply, yes, &format)
        }
        None => {
            if io::stdin().is_terminal() && io::stdout().is_terminal() {
                run_interactive_studio(root, explicit)
            } else {
                let (config, config_path, resolved_root) = match load_config(root, explicit) {
                    Ok(res) => res,
                    Err(err) => {
                        eprintln!("error: {}", err);
                        return ExitCode::from(2);
                    }
                };
                let recs = recommend_config(&resolved_root, &config);
                render_show_cli(config_path.as_deref(), &resolved_root, &config, recs.len());
                if !recs.is_empty() {
                    println!();
                    render_recommendations_cli(&recs);
                }
                ExitCode::SUCCESS
            }
        }
    }
}

fn toggle_categories(
    root: &Path,
    explicit: Option<&Path>,
    raw_cats: &[String],
    enabled: bool,
) -> ExitCode {
    let cats = match parse_category_args(raw_cats) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("error: {}", e);
            return ExitCode::from(2);
        }
    };
    let (path, resolved_root, text, _config) = match require_config_file(root, explicit) {
        Ok(res) => res,
        Err(code) => return code,
    };
    let mut updated = text;
    for cat in &cats {
        updated = match set_category_enabled(&updated, *cat, enabled) {
            Ok(u) => u,
            Err(e) => {
                eprintln!("error: {}", e);
                return ExitCode::from(2);
            }
        };
    }
    let new_cfg = match write_and_validate(&path, &resolved_root, &updated) {
        Ok(c) => c,
        Err(code) => return code,
    };
    let names: Vec<&str> = cats.iter().map(|c| c.as_str()).collect();
    println!(
        "{} {}",
        if enabled { "enabled" } else { "disabled" },
        names.join(", ")
    );
    print_doctor_summary(&resolved_root, &new_cfg);
    ExitCode::SUCCESS
}

fn edit_list_prompt(label: &str, current: &[String], placeholder: &str) -> io::Result<String> {
    let default = current.join(", ");
    let mut prompt = input(label).required(false);
    if !default.is_empty() {
        prompt = prompt.default_input(&default).placeholder(&default);
    } else {
        prompt = prompt.placeholder(placeholder);
    }
    prompt.interact()
}

fn edit_opt_string_prompt(
    label: &str,
    current: &Option<String>,
    placeholder: &str,
) -> io::Result<String> {
    let default = current.clone().unwrap_or_default();
    let mut prompt = input(label).required(false);
    if !default.is_empty() {
        prompt = prompt.default_input(&default).placeholder(&default);
    } else {
        prompt = prompt.placeholder(placeholder);
    }
    prompt.interact()
}

fn edit_usize_prompt(label: &str, current: usize) -> io::Result<String> {
    let default = current.to_string();
    input(label)
        .default_input(&default)
        .placeholder(&default)
        .validate(|s: &String| match s.trim().parse::<usize>() {
            Ok(_) => Ok(()),
            Err(_) => Err("Please enter a non-negative integer."),
        })
        .interact()
}

fn run_interactive_studio(root: &Path, explicit: Option<&Path>) -> ExitCode {
    configure_colors();
    let _ = ctrlc::set_handler(|| {});
    let color = use_color();

    let (initial_cfg, config_path, resolved_root) = match load_config(root, explicit) {
        Ok(res) => res,
        Err(err) => {
            eprintln!("error: {}", err);
            return ExitCode::from(2);
        }
    };

    let Some(target_path) = config_path else {
        let header = format!(
            "valint v{} — Configuration studio",
            env!("CARGO_PKG_VERSION")
        );
        if let Err(e) = intro(if color {
            style(header).bold().to_string()
        } else {
            header
        }) {
            return handle_prompt_err(e);
        }
        let run_setup = match confirm(format!(
            "No {} found in {}. Run setup wizard now?",
            CONFIG_FILE_NAME,
            resolved_root.display()
        ))
        .initial_value(true)
        .interact()
        {
            Ok(v) => v,
            Err(e) => return handle_prompt_err(e),
        };
        if run_setup {
            let _ = outro("Launching setup wizard...");
            return crate::init::run_init(&resolved_root, false, false, None);
        }
        let _ = outro_cancel("Cancelled — no files were created.");
        return ExitCode::SUCCESS;
    };

    let original_toml = match fs::read_to_string(&target_path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("error: failed to read {}: {}", target_path.display(), e);
            return ExitCode::from(1);
        }
    };
    let mut working_toml = original_toml.clone();
    let mut current_cfg = initial_cfg;
    let mut dirty = false;

    let header = format!(
        "valint v{} — Configuration studio",
        env!("CARGO_PKG_VERSION")
    );
    if let Err(e) = intro(if color {
        style(header).bold().to_string()
    } else {
        header
    }) {
        return handle_prompt_err(e);
    }

    loop {
        let recs = recommend_config(&resolved_root, &current_cfg);
        let title = if dirty {
            "Current configuration (unsaved changes)"
        } else {
            "Current configuration"
        };
        if let Err(e) = note(
            title,
            format_overview(Some(&target_path), &resolved_root, &current_cfg, recs.len()),
        ) {
            return handle_prompt_err(e);
        }

        let rec_label = if recs.is_empty() {
            "Recommendations (all clean)".to_string()
        } else {
            format!("Recommendations ({} available)", recs.len())
        };
        let mut menu = select("What would you like to configure?")
            .item(
                MenuAction::Recommendations,
                rec_label,
                "Review and apply smart suggestions for this repo",
            )
            .item(
                MenuAction::Categories,
                "Toggle lint categories",
                "Enable or disable any of the 9 categories",
            )
            .item(
                MenuAction::Rules,
                "Configure rule severities",
                "Override individual rules or reset to defaults",
            )
            .item(
                MenuAction::Project,
                "Edit project settings",
                "sources, tests, strict mode, ignore aliases & forbidden ignores",
            )
            .item(
                MenuAction::Tune,
                "Tune category settings",
                "Thresholds, languages, logging guards, and spec files",
            );

        if dirty {
            menu = menu
                .item(
                    MenuAction::SaveAndExit,
                    "Save & exit",
                    "Write changes and run doctor check",
                )
                .item(
                    MenuAction::Discard,
                    "Discard changes & exit",
                    "Leave .valintconfig untouched",
                );
        } else {
            menu = menu.item(MenuAction::Exit, "Exit", "Close configuration studio");
        }

        let choice = match menu.interact() {
            Ok(c) => c,
            Err(e) => return handle_prompt_err(e),
        };

        match choice {
            MenuAction::Recommendations => {
                if recs.is_empty() {
                    let _ = log::success("No recommendations — your configuration looks great.");
                    continue;
                }
                let defaults: Vec<usize> = recs
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.impact != RecommendationImpact::Low)
                    .map(|(i, _)| i)
                    .collect();
                let mut prompt = multiselect("Select recommendations to apply")
                    .required(false)
                    .initial_values(defaults);
                for (i, rec) in recs.iter().enumerate() {
                    prompt = prompt.item(
                        i,
                        format!("[{}] {}", rec.impact.cli_badge(), rec.title),
                        &rec.reason,
                    );
                }
                let chosen = match prompt.interact() {
                    Ok(v) => v,
                    Err(e) => return handle_prompt_err(e),
                };
                if chosen.is_empty() {
                    continue;
                }
                let selected: Vec<Recommendation> =
                    chosen.into_iter().map(|i| recs[i].clone()).collect();
                match apply_recommendations(&working_toml, &selected) {
                    Ok(next) => {
                        if let Ok(parsed) = toml::from_str::<Config>(&next) {
                            working_toml = next;
                            current_cfg = parsed;
                            dirty = working_toml != original_toml;
                            let _ = log::success(format!(
                                "Queued {} recommendation{} (save to write).",
                                selected.len(),
                                if selected.len() == 1 { "" } else { "s" }
                            ));
                        }
                    }
                    Err(e) => {
                        let _ = log::error(format!("Failed to apply recommendation: {}", e));
                    }
                }
            }
            MenuAction::Categories => {
                let initial: Vec<Category> = Category::ALL
                    .iter()
                    .copied()
                    .filter(|c| current_cfg.is_category_enabled(*c))
                    .collect();
                let mut prompt = multiselect("Enabled lint categories")
                    .required(false)
                    .initial_values(initial);
                for cat in Category::ALL {
                    prompt = prompt.item(*cat, cat.as_str(), "");
                }
                let selected = match prompt.interact() {
                    Ok(v) => v,
                    Err(e) => return handle_prompt_err(e),
                };
                let mut next = working_toml.clone();
                let mut ok = true;
                for cat in Category::ALL {
                    match set_category_enabled(&next, *cat, selected.contains(cat)) {
                        Ok(u) => next = u,
                        Err(e) => {
                            let _ = log::error(format!("Failed to update {}: {}", cat.as_str(), e));
                            ok = false;
                            break;
                        }
                    }
                }
                if ok {
                    if let Ok(parsed) = toml::from_str::<Config>(&next) {
                        working_toml = next;
                        current_cfg = parsed;
                        dirty = working_toml != original_toml;
                        let _ = log::success("Updated enabled categories.");
                    }
                }
            }
            MenuAction::Rules => {
                let mut cat_prompt = select("Pick a rule category");
                for cat in Category::ALL {
                    cat_prompt = cat_prompt.item(*cat, cat.as_str(), "");
                }
                let cat = match cat_prompt.interact() {
                    Ok(c) => c,
                    Err(e) => return handle_prompt_err(e),
                };
                let mut rule_prompt = select(format!("Select a `{}` rule", cat.as_str()));
                for r in ALL_RULES.iter().filter(|r| r.category == cat) {
                    let eff = current_cfg.severity_for(r.id, cat);
                    let marker = if current_cfg.rules.contains_key(r.id) {
                        format!("{} (override)", eff.as_str())
                    } else {
                        format!("{} (default)", eff.as_str())
                    };
                    rule_prompt =
                        rule_prompt.item(r.id, format!("{} [{}]", r.id, marker), r.description);
                }
                let rule_id = match rule_prompt.interact() {
                    Ok(id) => id,
                    Err(e) => return handle_prompt_err(e),
                };
                let current_eff = current_cfg.severity_for(rule_id, cat);
                let sev_choice = match select(format!("Severity for `{}`", rule_id))
                    .item(
                        RuleChoice::Set(Severity::Error),
                        "error",
                        "Fail the lint run",
                    )
                    .item(
                        RuleChoice::Set(Severity::Warning),
                        "warning",
                        "Warn (fails under --strict)",
                    )
                    .item(
                        RuleChoice::Set(Severity::Info),
                        "info",
                        "Informational note",
                    )
                    .item(RuleChoice::Set(Severity::Off), "off", "Disable this rule")
                    .item(
                        RuleChoice::Reset,
                        "Reset to default",
                        "Remove override from [rules]",
                    )
                    .item(RuleChoice::Cancel, "Cancel", "Keep current setting")
                    .initial_value(RuleChoice::Set(current_eff))
                    .interact()
                {
                    Ok(v) => v,
                    Err(e) => return handle_prompt_err(e),
                };
                let sev_opt = match sev_choice {
                    RuleChoice::Set(s) => Some(s),
                    RuleChoice::Reset => None,
                    RuleChoice::Cancel => continue,
                };
                match set_rule_severity(&working_toml, rule_id, sev_opt) {
                    Ok(next) => {
                        if let Ok(parsed) = toml::from_str::<Config>(&next) {
                            working_toml = next;
                            current_cfg = parsed;
                            dirty = working_toml != original_toml;
                            let _ = log::success(format!("Updated `{}`.", rule_id));
                        }
                    }
                    Err(e) => {
                        let _ = log::error(format!("Failed to update rule: {}", e));
                    }
                }
            }
            MenuAction::Project => {
                let raw_sources = match edit_list_prompt(
                    "Source paths (comma-separated)",
                    &current_cfg.project.sources,
                    "App, Sources",
                ) {
                    Ok(v) => v,
                    Err(e) => return handle_prompt_err(e),
                };
                let raw_tests = match edit_list_prompt(
                    "Test paths (comma-separated)",
                    &current_cfg.project.tests,
                    "Tests, UITests",
                ) {
                    Ok(v) => v,
                    Err(e) => return handle_prompt_err(e),
                };
                let strict = match confirm("Enable strict mode (treat warnings as errors)?")
                    .initial_value(current_cfg.project.strict)
                    .interact()
                {
                    Ok(v) => v,
                    Err(e) => return handle_prompt_err(e),
                };
                let raw_aliases = match edit_list_prompt(
                    "Ignore comment aliases (comma-separated)",
                    &current_cfg.project.ignore_aliases,
                    "design-ignore",
                ) {
                    Ok(v) => v,
                    Err(e) => return handle_prompt_err(e),
                };
                let raw_forbidden = match edit_list_prompt(
                    "Forbidden ignore markers (comma-separated)",
                    &current_cfg.project.forbidden_ignores,
                    "i18n-ignore",
                ) {
                    Ok(v) => v,
                    Err(e) => return handle_prompt_err(e),
                };

                let mut next = working_toml.clone();
                let updates = [
                    ("project.sources", raw_sources),
                    ("project.tests", raw_tests),
                    ("project.strict", strict.to_string()),
                    ("project.ignore_aliases", raw_aliases),
                    ("project.forbidden_ignores", raw_forbidden),
                ];
                let mut ok = true;
                for (k, v) in updates {
                    match set_config_key(&next, k, &v) {
                        Ok(u) => next = u,
                        Err(e) => {
                            let _ = log::error(format!("Invalid `{}`: {}", k, e));
                            ok = false;
                            break;
                        }
                    }
                }
                if ok {
                    if let Ok(parsed) = toml::from_str::<Config>(&next) {
                        working_toml = next;
                        current_cfg = parsed;
                        dirty = working_toml != original_toml;
                        let _ = log::success("Updated project settings.");
                    }
                }
            }
            MenuAction::Tune => {
                let tune_cat = match select("Choose a category to tune")
                    .item(Category::Swift, "swift", "File/function/type line limits")
                    .item(
                        Category::Logs,
                        "logs",
                        "Raw print, privacy guards, log language",
                    )
                    .item(
                        Category::Strings,
                        "strings",
                        "Comment language & max comment lines",
                    )
                    .item(
                        Category::I18n,
                        "i18n",
                        "Languages, accent checks, placeholder parity",
                    )
                    .item(
                        Category::Design,
                        "design",
                        "Allowed spacing/padding/radius & tint band",
                    )
                    .item(Category::Numbers, "numbers", "Allowed numeric literals")
                    .item(Category::Spec, "spec", "project.yml & .pbxproj paths")
                    .interact()
                {
                    Ok(c) => c,
                    Err(e) => return handle_prompt_err(e),
                };
                match tune_category(tune_cat, &working_toml, &current_cfg) {
                    Ok(Some((next, parsed))) => {
                        working_toml = next;
                        current_cfg = parsed;
                        dirty = working_toml != original_toml;
                        let _ = log::success(format!("Updated `{}` settings.", tune_cat.as_str()));
                    }
                    Ok(None) => {}
                    Err(e) => return handle_prompt_err(e),
                }
            }
            MenuAction::SaveAndExit => {
                if let Err(e) = fs::write(&target_path, &working_toml) {
                    let _ = log::error(format!("Failed to write {}: {}", target_path.display(), e));
                    return ExitCode::from(1);
                }
                let _ = log::success(format!("Saved {}", target_path.display()));
                let issues = validate_config(&resolved_root, &current_cfg);
                if issues.is_empty() {
                    let _ = log::success("Doctor check passed — configuration is valid");
                } else {
                    for issue in &issues {
                        match issue.severity {
                            Severity::Error => {
                                let _ = log::error(format!("doctor: {}", issue.message));
                            }
                            Severity::Warning => {
                                let _ = log::warning(format!("doctor: {}", issue.message));
                            }
                            Severity::Info | Severity::Off => {
                                let _ = log::info(format!("doctor: {}", issue.message));
                            }
                        }
                    }
                }
                let _ = outro(format!("Updated {} successfully.", CONFIG_FILE_NAME));
                return ExitCode::SUCCESS;
            }
            MenuAction::Discard => {
                let _ = outro_cancel("Discarded changes — .valintconfig unchanged.");
                return ExitCode::SUCCESS;
            }
            MenuAction::Exit => {
                let _ = outro("No changes made.");
                return ExitCode::SUCCESS;
            }
        }
    }
}

fn tune_category(
    cat: Category,
    toml_text: &str,
    cfg: &Config,
) -> io::Result<Option<(String, Config)>> {
    let mut updates: Vec<(&str, String)> = Vec::new();
    match cat {
        Category::Swift => {
            updates.push((
                "swift.max_file_lines",
                edit_usize_prompt("Max file lines", cfg.swift.max_file_lines)?,
            ));
            updates.push((
                "swift.max_function_lines",
                edit_usize_prompt("Max function lines", cfg.swift.max_function_lines)?,
            ));
            updates.push((
                "swift.max_type_lines",
                edit_usize_prompt("Max type lines", cfg.swift.max_type_lines)?,
            ));
        }
        Category::Logs => {
            let forbid_raw = confirm("Forbid raw print/debugPrint/NSLog/dump?")
                .initial_value(cfg.logs.forbid_raw_print)
                .interact()?;
            let require_privacy = confirm("Require .private for sensitive interpolations?")
                .initial_value(cfg.logs.require_privacy_for_sensitive)
                .interact()?;
            let forbid_empty = confirm("Forbid empty log messages?")
                .initial_value(cfg.logs.forbid_empty_log)
                .interact()?;
            let log_lang = edit_opt_string_prompt(
                "Log language (blank to unset)",
                &cfg.logs.log_language,
                "en",
            )?;
            updates.push(("logs.forbid_raw_print", forbid_raw.to_string()));
            updates.push((
                "logs.require_privacy_for_sensitive",
                require_privacy.to_string(),
            ));
            updates.push(("logs.forbid_empty_log", forbid_empty.to_string()));
            updates.push(("logs.log_language", log_lang));
        }
        Category::Strings => {
            let comment_lang = edit_opt_string_prompt(
                "Comment language (blank to unset)",
                &cfg.strings.comment_language,
                "en",
            )?;
            let max_lines = input("Max consecutive comment lines (blank to unset)")
                .required(false)
                .default_input(
                    &cfg.strings
                        .max_comment_lines
                        .map(|n| n.to_string())
                        .unwrap_or_default(),
                )
                .placeholder("4")
                .interact()?;
            updates.push(("strings.comment_language", comment_lang));
            updates.push(("strings.max_comment_lines", max_lines));
        }
        Category::I18n => {
            updates.push((
                "i18n.languages",
                edit_list_prompt("Languages (comma-separated)", &cfg.i18n.languages, "en, pt")?,
            ));
            updates.push((
                "i18n.forbid_accents_in",
                edit_list_prompt(
                    "Forbid accents in languages (comma-separated)",
                    &cfg.i18n.forbid_accents_in,
                    "en",
                )?,
            ));
            let parity = confirm("Check format placeholder parity?")
                .initial_value(cfg.i18n.check_placeholder_parity)
                .interact()?;
            updates.push(("i18n.check_placeholder_parity", parity.to_string()));
        }
        Category::Design => {
            updates.push((
                "design.allowed_spacing",
                edit_list_prompt(
                    "Allowed raw spacing values (comma-separated)",
                    &cfg.design.allowed_spacing,
                    "0",
                )?,
            ));
            updates.push((
                "design.allowed_padding",
                edit_list_prompt(
                    "Allowed raw padding values (comma-separated)",
                    &cfg.design.allowed_padding,
                    "0",
                )?,
            ));
            updates.push((
                "design.allowed_radius",
                edit_list_prompt(
                    "Allowed raw cornerRadius values (comma-separated)",
                    &cfg.design.allowed_radius,
                    "0",
                )?,
            ));
            let band_default = cfg
                .design
                .tint_band
                .map(|[a, b]| format!("{}, {}", a, b))
                .unwrap_or_default();
            let band = input("Tint band [min, max] (blank to unset)")
                .required(false)
                .default_input(&band_default)
                .placeholder("0.14, 0.19")
                .interact()?;
            updates.push(("design.tint_band", band));
            let forbid_hex = confirm("Forbid raw Color(hex:)/Color(red:) literals?")
                .initial_value(cfg.design.forbid_raw_hex_colors)
                .interact()?;
            updates.push(("design.forbid_raw_hex_colors", forbid_hex.to_string()));
        }
        Category::Numbers => {
            updates.push((
                "numbers.allowed",
                edit_list_prompt(
                    "Allowed numeric literals (comma-separated)",
                    &cfg.numbers.allowed,
                    "0, 1, -1, 2",
                )?,
            ));
            let ignore_const = confirm("Ignore numeric literals in constants?")
                .initial_value(cfg.numbers.ignore_constants)
                .interact()?;
            updates.push(("numbers.ignore_constants", ignore_const.to_string()));
        }
        Category::Spec => {
            updates.push((
                "spec.spec_file",
                edit_opt_string_prompt(
                    "XcodeGen spec file (blank to unset)",
                    &cfg.spec.spec_file,
                    "project.yml",
                )?,
            ));
            updates.push((
                "spec.pbxproj_file",
                edit_opt_string_prompt(
                    "Xcode project.pbxproj path (blank to unset)",
                    &cfg.spec.pbxproj_file,
                    "MyApp.xcodeproj/project.pbxproj",
                )?,
            ));
        }
        _ => return Ok(None),
    }

    let mut next = toml_text.to_string();
    for (k, v) in updates {
        match set_config_key(&next, k, &v) {
            Ok(u) => next = u,
            Err(e) => {
                let _ = log::error(format!("Invalid `{}`: {}", k, e));
                return Ok(None);
            }
        }
    }
    match toml::from_str::<Config>(&next) {
        Ok(parsed) => Ok(Some((next, parsed))),
        Err(e) => {
            let _ = log::error(format!("Config validation failed: {}", e));
            Ok(None)
        }
    }
}
