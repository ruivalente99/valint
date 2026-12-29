use crate::init_tui::{run_init_tui, WizardOutcome};
use cliclack::confirm;
use console::style;
use std::fs;
use std::io::{self, IsTerminal};
use std::path::Path;
use std::process::ExitCode;
use valint::config::{
    detect_project, render_config, validate_config, Config, InitOptions, InitPreset,
    CONFIG_FILE_NAME,
};
use valint::diagnostic::{Category, Severity};

const GITHUB_WORKFLOW_REL: &str = ".github/workflows/valint.yml";

const GITHUB_WORKFLOW_TEMPLATE: &str = r#"name: valint

on:
  pull_request:
  push:
    branches: [main]

jobs:
  lint:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7
      - uses: dtolnay/rust-toolchain@stable
      - name: Install valint
        run: cargo install valint --locked
      - name: Run valint
        run: valint check --format github
"#;

const XCODE_BUILD_PHASE_SNIPPET: &str = r#"# Xcode -> Target -> Build Phases -> + -> New Run Script Phase
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
if [ -x "$SRCROOT/.valint/bin/valint" ]; then
  "$SRCROOT/.valint/bin/valint" check --format xcode --root "$SRCROOT"
elif command -v valint >/dev/null 2>&1; then
  valint check --format xcode --root "$SRCROOT"
else
  echo "warning: valint not installed — run: valint upgrade --local"
fi"#;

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

pub fn run_init(root: &Path, force: bool, yes: bool, preset_arg: Option<&str>) -> ExitCode {
    let preset = match preset_arg {
        Some(raw) => match InitPreset::parse(raw) {
            Some(p) => Some(p),
            None => {
                eprintln!(
                    "error: unknown preset `{}` (valid: standard, strict, package, minimal)",
                    raw
                );
                return ExitCode::from(2);
            }
        },
        None => None,
    };

    let interactive = !yes && io::stdin().is_terminal() && io::stdout().is_terminal();
    if interactive {
        run_interactive(root, force, preset)
    } else {
        run_non_interactive(root, force, preset.unwrap_or(InitPreset::Standard))
    }
}

fn run_non_interactive(root: &Path, force: bool, preset: InitPreset) -> ExitCode {
    let target = root.join(CONFIG_FILE_NAME);
    if target.exists() && !force {
        eprintln!(
            "error: {} already exists (use --force to overwrite)",
            target.display()
        );
        return ExitCode::from(1);
    }

    let detection = detect_project(root);
    let opts = InitOptions::from_detection(&detection, preset);
    let content = render_config(&opts);

    if let Err(e) = fs::write(&target, content) {
        eprintln!("error: failed to write {}: {}", target.display(), e);
        return ExitCode::from(1);
    }

    let enabled: Vec<&str> = Category::ALL
        .iter()
        .copied()
        .filter(|c| opts.is_enabled(*c))
        .map(Category::as_str)
        .collect();

    println!("created {}", target.display());
    println!("  preset:     {}", opts.preset.as_str());
    println!("  sources:    {}", opts.sources.join(", "));
    if !opts.tests.is_empty() {
        println!("  tests:      {}", opts.tests.join(", "));
    }
    if !opts.catalogs.is_empty() {
        println!(
            "  catalogs:   {} ({})",
            opts.catalogs.len(),
            opts.languages.join(", ")
        );
    }
    println!("  categories: {}", enabled.join(", "));
    println!("  strict:     {}", opts.strict);

    ExitCode::SUCCESS
}

fn run_interactive(root: &Path, force: bool, initial_preset: Option<InitPreset>) -> ExitCode {
    configure_colors();
    let _ = ctrlc::set_handler(|| {});
    let color = use_color();

    let detection = detect_project(root);
    let result = match run_init_tui(root, &detection, force, initial_preset, color) {
        Ok(WizardOutcome::Completed(res)) => res,
        Ok(WizardOutcome::Cancelled) => {
            if color {
                println!(
                    "{}",
                    style("Setup cancelled — no files were modified.").dim()
                );
            } else {
                println!("Setup cancelled — no files were modified.");
            }
            return ExitCode::from(130);
        }
        Err(e) => {
            eprintln!("error: interactive setup failed: {}", e);
            return ExitCode::from(1);
        }
    };

    let target = root.join(CONFIG_FILE_NAME);
    let content = render_config(&result.opts);
    if let Err(e) = fs::write(&target, &content) {
        eprintln!("error: failed to write {}: {}", target.display(), e);
        return ExitCode::from(1);
    }

    if color {
        println!(
            "{} Wrote {}",
            style("✓").green().bold(),
            style(target.display()).bold()
        );
    } else {
        println!("✓ Wrote {}", target.display());
    }

    let enabled: Vec<&str> = Category::ALL
        .iter()
        .copied()
        .filter(|c| result.opts.is_enabled(*c))
        .map(Category::as_str)
        .collect();
    println!("  preset:     {}", result.opts.preset.as_str());
    println!("  sources:    {}", result.opts.sources.join(", "));
    if !result.opts.tests.is_empty() {
        println!("  tests:      {}", result.opts.tests.join(", "));
    }
    println!("  categories: {}", enabled.join(", "));
    println!("  strict:     {}", result.opts.strict);

    match toml::from_str::<Config>(&content) {
        Ok(cfg) => {
            let issues = validate_config(root, &cfg);
            if issues.is_empty() {
                if color {
                    println!(
                        "{} Doctor check passed — configuration is valid",
                        style("✓").green().bold()
                    );
                } else {
                    println!("✓ Doctor check passed — configuration is valid");
                }
            } else {
                for issue in &issues {
                    let tag = match (color, issue.severity) {
                        (true, Severity::Error) => style("✗").red().bold().to_string(),
                        (true, Severity::Warning) => style("!").yellow().bold().to_string(),
                        (true, Severity::Info | Severity::Off) => style("i").cyan().to_string(),
                        (false, Severity::Error) => "✗".to_string(),
                        (false, Severity::Warning) => "!".to_string(),
                        (false, Severity::Info | Severity::Off) => "i".to_string(),
                    };
                    println!("{} doctor: {}", tag, issue.message);
                }
            }
        }
        Err(e) => {
            eprintln!("error: generated config failed to parse: {}", e);
            return ExitCode::from(1);
        }
    }

    if result.generate_github_workflow {
        let wf_path = root.join(GITHUB_WORKFLOW_REL);
        let write_wf = if wf_path.exists() && !force {
            match confirm(format!(
                "{} already exists. Overwrite it?",
                GITHUB_WORKFLOW_REL
            ))
            .initial_value(false)
            .interact()
            {
                Ok(v) => v,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => {
                    println!("Skipped {}", GITHUB_WORKFLOW_REL);
                    false
                }
                Err(e) => {
                    eprintln!("error: interactive prompt failed: {}", e);
                    return ExitCode::from(1);
                }
            }
        } else {
            true
        };
        if write_wf {
            if let Some(parent) = wf_path.parent() {
                if let Err(e) = fs::create_dir_all(parent) {
                    eprintln!("error: failed to create {}: {}", parent.display(), e);
                    return ExitCode::from(1);
                }
            }
            if let Err(e) = fs::write(&wf_path, GITHUB_WORKFLOW_TEMPLATE) {
                eprintln!("error: failed to write {}: {}", wf_path.display(), e);
                return ExitCode::from(1);
            }
            if color {
                println!("{} Wrote {}", style("✓").green().bold(), wf_path.display());
            } else {
                println!("✓ Wrote {}", wf_path.display());
            }
        } else {
            println!("Skipped {}", GITHUB_WORKFLOW_REL);
        }
    }

    if result.show_xcode_snippet {
        println!();
        if color {
            println!("{}", style("Xcode Run Script Build Phase:").bold());
        } else {
            println!("Xcode Run Script Build Phase:");
        }
        println!("{}", XCODE_BUILD_PHASE_SNIPPET);
    }

    println!();
    if color {
        println!("{}", style("Next steps:").bold());
    } else {
        println!("Next steps:");
    }
    println!("  valint check    Run all enabled checks");
    println!("  valint doctor   Validate config & referenced paths");
    println!("  valint config   Edit settings & inspect recommendations");
    println!("  valint upgrade  Update global or local valint binary");

    ExitCode::SUCCESS
}
