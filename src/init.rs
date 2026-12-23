use cliclack::{confirm, input, intro, log, multiselect, note, outro, outro_cancel, select};
use console::style;
use std::fs;
use std::io::{self, IsTerminal};
use std::path::Path;
use std::process::ExitCode;
use valint::config::{
    detect_project, render_config, validate_config, Config, InitOptions, InitPreset,
    ProjectDetection, CONFIG_FILE_NAME,
};
use valint::diagnostic::{Category, Severity};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PresetChoice {
    Preset(InitPreset),
    Custom,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExtraChoice {
    GithubWorkflow,
    XcodeSnippet,
}

const ASCII_MARK: &str = r#"             _ _       _
__   ____ _ | (_)_ __ | |_
\ \ / / _` || | | '_ \| __|
 \ V / (_| || | | | | | |_
  \_/ \__,_||_|_|_| |_|\__|"#;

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
      - uses: actions/checkout@v4
      - uses: dtolnay/rust-toolchain@stable
      - name: Install valint
        run: cargo install valint --locked
      - name: Run valint
        run: valint check --format github
"#;

const XCODE_BUILD_PHASE_SNIPPET: &str = r#"# Xcode -> Target -> Build Phases -> + -> New Run Script Phase
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
if command -v valint >/dev/null 2>&1; then
  valint check --format xcode --root "$SRCROOT"
else
  echo "warning: valint not installed — run: cargo install valint"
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

fn category_description(cat: Category) -> &'static str {
    match cat {
        Category::Design => "Spacing, padding, radius, tint band, raw colors",
        Category::I18n => "String catalog (.xcstrings) parity, stale & accents",
        Category::Strings => "Hardcoded UI copy, verbatim text, comment language",
        Category::Logs => "Raw print, log language, sensitive values, empty logs",
        Category::Swift => "Force-unwrap/try/cast, concurrency, complexity",
        Category::Numbers => "Unexplained numeric literals in source code",
        Category::Tests => "Empty tests, missing assertions, sleeps, skipped",
        Category::A11y => "Accessibility labels, silent charts, Dynamic Type",
        Category::Spec => "XcodeGen project.yml & bundle resource checks",
    }
}

fn parse_csv(raw: &str) -> Vec<String> {
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn format_detection_summary(detection: &ProjectDetection) -> String {
    let mut lines = Vec::new();
    lines.push(format!("Sources:     {}", detection.sources.join(", ")));
    if detection.tests.is_empty() {
        lines.push("Tests:       (none detected)".to_string());
    } else {
        lines.push(format!("Tests:       {}", detection.tests.join(", ")));
    }
    if detection.catalogs.is_empty() {
        lines.push("Catalogs:    (none detected)".to_string());
    } else {
        let count = detection.catalogs.len();
        let preview = if count <= 3 {
            detection.catalogs.join(", ")
        } else {
            format!(
                "{}, {} (+{} more)",
                detection.catalogs[0],
                detection.catalogs[1],
                count - 2
            )
        };
        lines.push(format!("Catalogs:    {} ({})", preview, count));
        lines.push(format!(
            "Languages:   {}",
            detection.detected_languages.join(", ")
        ));
    }
    let mut project_files = Vec::new();
    if detection.has_package_swift {
        project_files.push("Package.swift");
    }
    if detection.spec_file.is_some() {
        project_files.push("project.yml");
    }
    if let Some(ref pbx) = detection.pbxproj_file {
        project_files.push(pbx.as_str());
    }
    if !project_files.is_empty() {
        lines.push(format!("Project:     {}", project_files.join(", ")));
    }
    lines.join("\n")
}

fn is_cancelled(err: &io::Error) -> bool {
    err.kind() == io::ErrorKind::Interrupted
}

fn handle_prompt_err(err: io::Error) -> ExitCode {
    if is_cancelled(&err) {
        let _ = outro_cancel("Setup cancelled — no files were modified.");
        ExitCode::from(130)
    } else {
        eprintln!("error: interactive prompt failed: {}", err);
        ExitCode::from(1)
    }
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
    // Register a no-op Ctrl+C handler so SIGINT is delivered to cliclack as
    // io::ErrorKind::Interrupted — allowing it to restore the terminal cursor,
    // render the cancelled prompt, and exit cleanly with code 130.
    let _ = ctrlc::set_handler(|| {});
    let color = use_color();
    let version = env!("CARGO_PKG_VERSION");

    if color {
        println!("{}", style(ASCII_MARK).cyan().bold());
    } else {
        println!("{}", ASCII_MARK);
    }
    println!();

    let header = format!("valint v{} — Interactive setup wizard", version);
    if let Err(e) = intro(if color {
        style(header).bold().to_string()
    } else {
        header
    }) {
        return handle_prompt_err(e);
    }

    let detection = detect_project(root);
    if let Err(e) = note("Detected project", format_detection_summary(&detection)) {
        return handle_prompt_err(e);
    }

    let target = root.join(CONFIG_FILE_NAME);
    if target.exists() && !force {
        let overwrite = match confirm(format!(
            "{} already exists. Overwrite it?",
            CONFIG_FILE_NAME
        ))
        .initial_value(false)
        .interact()
        {
            Ok(v) => v,
            Err(e) => return handle_prompt_err(e),
        };
        if !overwrite {
            let _ = outro_cancel(format!(
                "Kept existing {} — nothing changed.",
                CONFIG_FILE_NAME
            ));
            return ExitCode::SUCCESS;
        }
    }

    // Step 1: Preset selection
    let recommended = detection.recommended_preset();
    let default_choice = PresetChoice::Preset(initial_preset.unwrap_or(recommended));
    let mut preset_prompt = select("Choose a setup preset");
    for preset in InitPreset::ALL {
        let label = if *preset == recommended {
            format!("{} (recommended)", preset.label())
        } else {
            preset.label().to_string()
        };
        preset_prompt =
            preset_prompt.item(PresetChoice::Preset(*preset), label, preset.description());
    }
    let choice = match preset_prompt
        .item(
            PresetChoice::Custom,
            "Custom",
            "Customize paths, categories, strictness, and languages",
        )
        .initial_value(default_choice)
        .interact()
    {
        Ok(c) => c,
        Err(e) => return handle_prompt_err(e),
    };

    let (selected_preset, is_custom) = match choice {
        PresetChoice::Preset(p) => (p, false),
        PresetChoice::Custom => (initial_preset.unwrap_or(recommended), true),
    };
    let mut opts = InitOptions::from_detection(&detection, selected_preset);

    // Step 2: Confirm or customize source & test paths
    let default_sources = opts.sources.join(", ");
    let raw_sources: String = match input("Source paths (comma-separated)")
        .default_input(&default_sources)
        .placeholder(&default_sources)
        .validate(|s: &String| {
            if parse_csv(s).is_empty() {
                Err("Please enter at least one source path.")
            } else {
                Ok(())
            }
        })
        .interact()
    {
        Ok(v) => v,
        Err(e) => return handle_prompt_err(e),
    };
    opts.sources = parse_csv(&raw_sources);

    let default_tests = opts.tests.join(", ");
    let mut test_prompt =
        input("Test paths (comma-separated, leave blank for none)").required(false);
    if !default_tests.is_empty() {
        test_prompt = test_prompt
            .default_input(&default_tests)
            .placeholder(&default_tests);
    } else {
        test_prompt = test_prompt.placeholder("Tests, UITests");
    }
    let raw_tests: String = match test_prompt.interact() {
        Ok(v) => v,
        Err(e) => return handle_prompt_err(e),
    };
    opts.tests = parse_csv(&raw_tests);

    // Steps 3-5: Full category, strictness, and language customization (Custom preset only)
    if is_custom {
        let initial_cats: Vec<Category> = opts.enabled_categories.clone();
        let mut cat_prompt = multiselect("Enable lint categories")
            .required(false)
            .initial_values(initial_cats);
        for cat in Category::ALL {
            cat_prompt = cat_prompt.item(*cat, cat.as_str(), category_description(*cat));
        }
        opts.enabled_categories = match cat_prompt.interact() {
            Ok(cats) => cats,
            Err(e) => return handle_prompt_err(e),
        };

        opts.strict = match confirm("Enable strict mode (treat warnings as errors)?")
            .initial_value(opts.strict)
            .interact()
        {
            Ok(v) => v,
            Err(e) => return handle_prompt_err(e),
        };

        if !detection.catalogs.is_empty() || opts.is_enabled(Category::I18n) {
            let default_langs = opts.languages.join(", ");
            let raw_langs: String = match input("Localization languages (comma-separated)")
                .default_input(&default_langs)
                .placeholder("en, pt")
                .validate(|s: &String| {
                    if parse_csv(s).is_empty() {
                        Err("Please enter at least one language code (e.g. en).")
                    } else {
                        Ok(())
                    }
                })
                .interact()
            {
                Ok(v) => v,
                Err(e) => return handle_prompt_err(e),
            };
            opts.languages = parse_csv(&raw_langs);
        }
    }

    // Step 6: Optional extras
    let extras = match multiselect("Optional extras")
        .required(false)
        .item(
            ExtraChoice::GithubWorkflow,
            format!("Generate GitHub Actions workflow ({})", GITHUB_WORKFLOW_REL),
            "Runs valint on pull requests and pushes",
        )
        .item(
            ExtraChoice::XcodeSnippet,
            "Show Xcode Build Phase snippet",
            "Print a copy-paste Run Script phase for inline diagnostics",
        )
        .interact()
    {
        Ok(v) => v,
        Err(e) => return handle_prompt_err(e),
    };

    // Write .valintconfig
    let content = render_config(&opts);
    if let Err(e) = fs::write(&target, &content) {
        let _ = log::error(format!("Failed to write {}: {}", target.display(), e));
        return ExitCode::from(1);
    }
    let _ = log::success(format!("Wrote {}", target.display()));

    // Verify immediately with validate_config
    match toml::from_str::<Config>(&content) {
        Ok(cfg) => {
            let issues = validate_config(root, &cfg);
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
        }
        Err(e) => {
            let _ = log::error(format!("Generated config failed to parse: {}", e));
            return ExitCode::from(1);
        }
    }

    // Extras
    if extras.contains(&ExtraChoice::GithubWorkflow) {
        let wf_path = root.join(GITHUB_WORKFLOW_REL);
        let write_wf = if wf_path.exists() {
            match confirm(format!(
                "{} already exists. Overwrite it?",
                GITHUB_WORKFLOW_REL
            ))
            .initial_value(false)
            .interact()
            {
                Ok(v) => v,
                Err(e) => return handle_prompt_err(e),
            }
        } else {
            true
        };
        if write_wf {
            if let Some(parent) = wf_path.parent() {
                if let Err(e) = fs::create_dir_all(parent) {
                    let _ = log::error(format!("Failed to create {}: {}", parent.display(), e));
                    return ExitCode::from(1);
                }
            }
            if let Err(e) = fs::write(&wf_path, GITHUB_WORKFLOW_TEMPLATE) {
                let _ = log::error(format!("Failed to write {}: {}", wf_path.display(), e));
                return ExitCode::from(1);
            }
            let _ = log::success(format!("Wrote {}", wf_path.display()));
        } else {
            let _ = log::info(format!("Skipped {}", GITHUB_WORKFLOW_REL));
        }
    }

    if extras.contains(&ExtraChoice::XcodeSnippet) {
        let _ = note("Xcode Run Script Build Phase", XCODE_BUILD_PHASE_SNIPPET);
    }

    let next_steps = "valint check    Run all enabled checks\nvalint doctor   Validate config & referenced paths\nvalint rules    Browse all available rules\nvalint fix      Auto-fix .xcstrings catalogs";
    let _ = note("Next steps", next_steps);
    let _ = outro(format!(
        "All set! Configured {} successfully.",
        CONFIG_FILE_NAME
    ));

    ExitCode::SUCCESS
}
