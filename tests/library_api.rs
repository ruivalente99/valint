use serde_json::Value;
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use valint::diagnostic::rule_default_severity;
use valint::{
    format_diagnostics, Category, CheckOptions, CheckReport, Config, Diagnostic, DoctorIssue,
    FixStats, OutputFormat, RuleMeta, Severity, ValintEngine, ALL_RULES, CONFIG_FILE_NAME,
};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "valint-lib-api-{}-{}-{}",
        name,
        std::process::id(),
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_file(base: &Path, rel: &str, content: &str) {
    let path = base.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

#[test]
fn crate_root_reexports_are_usable() {
    assert_eq!(CONFIG_FILE_NAME, ".valintconfig");

    let meta: &RuleMeta = &ALL_RULES[0];
    assert!(!meta.id.is_empty());

    let issue = DoctorIssue {
        severity: Severity::Warning,
        message: "sample warning".to_string(),
    };
    assert_eq!(issue.severity, Severity::Warning);

    let stats = FixStats {
        path: "Localizable.xcstrings".to_string(),
        removed_comments: 1,
        removed_stale: 2,
        synced_twins: 3,
    };
    assert_eq!(stats.removed_stale, 2);

    let mut config = Config::default();
    config.project.sources = vec!["Sources".to_string()];
    let engine = ValintEngine::from_config(PathBuf::from("."), config);
    assert!(engine.config_path.is_none());

    let diag = Diagnostic::new(
        "Sources/App.swift",
        1,
        1,
        "swift/force-try",
        Category::Swift,
        Severity::Error,
        "avoid try!",
    )
    .with_hint("handle the error");
    assert_eq!(diag.hint.as_deref(), Some("handle the error"));

    let report = CheckReport {
        diagnostics: vec![diag],
        files_scanned: 1,
        elapsed: Duration::from_millis(5),
    };
    assert_eq!(report.error_count(), 1);

    let rendered = format_diagnostics(
        &report.diagnostics,
        OutputFormat::Summary,
        Path::new("."),
        report.files_scanned,
        report.elapsed,
    );
    assert!(rendered.contains("1 errors"));
}

#[test]
fn all_rules_registry_invariants() {
    assert_eq!(ALL_RULES.len(), 55);

    let mut seen_ids = HashSet::new();
    let mut seen_categories = HashSet::new();

    for rule in ALL_RULES {
        assert!(!rule.id.is_empty(), "rule id must not be empty");
        assert!(
            !rule.description.is_empty(),
            "rule description must not be empty for {}",
            rule.id
        );
        assert!(
            seen_ids.insert(rule.id),
            "duplicate rule id found: {}",
            rule.id
        );
        let expected_prefix = format!("{}/", rule.category.as_str());
        assert!(
            rule.id.starts_with(&expected_prefix),
            "rule {} should start with {}",
            rule.id,
            expected_prefix
        );
        assert_eq!(rule_default_severity(rule.id), rule.default_severity);
        seen_categories.insert(rule.category);
    }

    for &category in Category::ALL {
        assert!(
            seen_categories.contains(&category),
            "category {:?} has no registered rules",
            category
        );
    }

    assert_eq!(
        rule_default_severity("unknown/does-not-exist"),
        Severity::Warning
    );
}

#[test]
fn engine_from_config_and_check_options_filtering() {
    let root = temp_dir("filtering");
    write_file(
        &root,
        "App/Sample.swift",
        r#"
func demo() {
    print("debug")
    let _ = try! JSONDecoder().decode(Int.self, from: Data())
}
"#,
    );
    write_file(
        &root,
        "Extra/OnlyHere.swift",
        r#"
func extra() {
    let _ = foo as! String
}
"#,
    );

    let mut config = Config::default();
    config.project.sources = vec!["App".to_string()];
    config.logs.paths = vec!["App".to_string()];
    config.swift.paths = vec!["App".to_string()];

    let engine = ValintEngine::from_config(root.clone(), config);

    // Only Swift category
    let only_swift = CheckOptions::default().with_only([Category::Swift]);
    assert!(only_swift.includes(Category::Swift));
    assert!(!only_swift.includes(Category::Logs));
    let swift_report = engine.check(&only_swift);
    assert_eq!(swift_report.files_scanned, 1);
    assert!(swift_report
        .diagnostics
        .iter()
        .all(|d| d.category == Category::Swift));
    assert!(swift_report
        .diagnostics
        .iter()
        .any(|d| d.rule == "swift/force-try"));

    // Skip takes precedence over only
    let skip_wins = CheckOptions::default()
        .with_only([Category::Swift, Category::Logs])
        .with_skip([Category::Swift]);
    assert!(!skip_wins.includes(Category::Swift));
    assert!(skip_wins.includes(Category::Logs));
    let logs_report = engine.check(&skip_wins);
    assert!(logs_report
        .diagnostics
        .iter()
        .all(|d| d.category == Category::Logs));
    assert!(logs_report
        .diagnostics
        .iter()
        .any(|d| d.rule == "logs/raw-print"));

    // Strict builder flag
    let strict_opts = CheckOptions::default().with_strict(true);
    assert!(strict_opts.strict);
    assert!(!CheckOptions::default().with_strict(false).strict);

    // Extra paths override which directories are discovered and loaded
    let mut extra_config = Config::default();
    extra_config.project.sources = vec!["App".to_string(), "Extra".to_string()];
    let extra_engine = ValintEngine::from_config(root.clone(), extra_config);
    let extra_opts = CheckOptions::default()
        .with_only([Category::Swift])
        .with_extra_paths(["Extra"]);
    let extra_report = extra_engine.check(&extra_opts);
    assert_eq!(extra_report.files_scanned, 1);
    assert!(extra_report
        .diagnostics
        .iter()
        .any(|d| d.rule == "swift/force-cast"));
    assert!(extra_report
        .diagnostics
        .iter()
        .all(|d| d.path.ends_with("Extra/OnlyHere.swift")));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn check_report_counts_and_has_failure() {
    let error_diag = Diagnostic::new(
        "App/A.swift",
        1,
        1,
        "swift/force-try",
        Category::Swift,
        Severity::Error,
        "error",
    );
    let warn_diag = Diagnostic::new(
        "App/A.swift",
        2,
        1,
        "swift/force-unwrap",
        Category::Swift,
        Severity::Warning,
        "warning",
    );
    let info_diag = Diagnostic::new(
        "App/A.swift",
        3,
        1,
        "swift/todo-comment",
        Category::Swift,
        Severity::Info,
        "info",
    );

    let empty = CheckReport {
        diagnostics: vec![],
        files_scanned: 0,
        elapsed: Duration::ZERO,
    };
    assert_eq!(empty.error_count(), 0);
    assert_eq!(empty.warning_count(), 0);
    assert_eq!(empty.info_count(), 0);
    assert!(!empty.has_failure(false));
    assert!(!empty.has_failure(true));

    let info_only = CheckReport {
        diagnostics: vec![info_diag.clone()],
        files_scanned: 1,
        elapsed: Duration::ZERO,
    };
    assert_eq!(info_only.info_count(), 1);
    assert!(!info_only.has_failure(false));
    assert!(!info_only.has_failure(true));

    let warn_only = CheckReport {
        diagnostics: vec![warn_diag.clone(), info_diag.clone()],
        files_scanned: 1,
        elapsed: Duration::ZERO,
    };
    assert_eq!(warn_only.error_count(), 0);
    assert_eq!(warn_only.warning_count(), 1);
    assert_eq!(warn_only.info_count(), 1);
    assert!(!warn_only.has_failure(false));
    assert!(warn_only.has_failure(true));

    let mixed = CheckReport {
        diagnostics: vec![error_diag, warn_diag, info_diag],
        files_scanned: 1,
        elapsed: Duration::ZERO,
    };
    assert_eq!(mixed.error_count(), 1);
    assert_eq!(mixed.warning_count(), 1);
    assert_eq!(mixed.info_count(), 1);
    assert!(mixed.has_failure(false));
    assert!(mixed.has_failure(true));
}

#[test]
fn format_diagnostics_all_output_formats() {
    let root = Path::new("/tmp/valint-project");
    let diags = vec![
        Diagnostic::new(
            root.join("App/View.swift"),
            10,
            5,
            "swift/force-try",
            Category::Swift,
            Severity::Error,
            "avoid try!",
        ),
        Diagnostic::new(
            root.join("App/View.swift"),
            14,
            9,
            "logs/empty-message",
            Category::Logs,
            Severity::Warning,
            "empty log",
        ),
        Diagnostic::new(
            root.join("App/View.swift"),
            20,
            1,
            "swift/todo-comment",
            Category::Swift,
            Severity::Info,
            "TODO found",
        ),
        Diagnostic::new(
            root.join("App/View.swift"),
            25,
            1,
            "i18n/orphan-key",
            Category::I18n,
            Severity::Off,
            "disabled",
        ),
    ];
    let elapsed = Duration::from_millis(42);

    // Format parsing aliases
    assert_eq!(OutputFormat::parse("cli"), Some(OutputFormat::Cli));
    assert_eq!(OutputFormat::parse("pretty"), Some(OutputFormat::Cli));
    assert_eq!(OutputFormat::parse("xcode"), Some(OutputFormat::Xcode));
    assert_eq!(OutputFormat::parse("json"), Some(OutputFormat::Json));
    assert_eq!(OutputFormat::parse("gha"), Some(OutputFormat::Github));
    assert_eq!(OutputFormat::parse("stats"), Some(OutputFormat::Summary));
    assert_eq!(OutputFormat::parse("xml"), None);

    // CLI (tolerates optional ANSI color sequences when stdout is a TTY)
    let cli = format_diagnostics(&diags, OutputFormat::Cli, root, 3, elapsed);
    assert!(cli.contains("App/View.swift:10:5"));
    assert!(cli.contains("[swift/force-try]"));
    assert!(cli.contains("avoid try!"));
    assert!(cli.contains("valint: 1 errors, 1 warnings, 1 info (3 files in 42ms)"));

    // Xcode
    let xcode = format_diagnostics(&diags, OutputFormat::Xcode, root, 3, elapsed);
    assert!(xcode.contains("App/View.swift:10: error: [valint] swift/force-try: avoid try!"));
    assert!(xcode.contains("App/View.swift:14: warning: [valint] logs/empty-message: empty log"));
    assert!(xcode.contains("App/View.swift:20: note: [valint] swift/todo-comment: TODO found"));
    assert!(!xcode.contains("i18n/orphan-key"));

    // JSON
    let json_str = format_diagnostics(&diags, OutputFormat::Json, root, 3, elapsed);
    let parsed: Value = serde_json::from_str(&json_str).expect("valid JSON");
    assert_eq!(parsed["files_scanned"], 3);
    assert_eq!(parsed["elapsed_ms"], 42);
    assert_eq!(parsed["errors"], 1);
    assert_eq!(parsed["warnings"], 1);
    assert_eq!(parsed["info"], 1);
    assert_eq!(parsed["diagnostics"].as_array().unwrap().len(), 4);

    // GitHub Actions
    let gh = format_diagnostics(&diags, OutputFormat::Github, root, 3, elapsed);
    assert!(
        gh.contains("::error file=App/View.swift,line=10,col=5,title=swift/force-try::avoid try!")
    );
    assert!(gh.contains(
        "::warning file=App/View.swift,line=14,col=9,title=logs/empty-message::empty log"
    ));
    assert!(gh.contains(
        "::notice file=App/View.swift,line=20,col=1,title=swift/todo-comment::TODO found"
    ));
    assert!(!gh.contains("i18n/orphan-key"));

    // Summary
    let summary = format_diagnostics(&diags, OutputFormat::Summary, root, 3, elapsed);
    assert!(summary.contains("valint summary: 1 errors, 1 warnings, 1 info (3 files in 42ms)"));
    assert!(summary.contains("By category:"));
    assert!(summary.contains("swift"));
    assert!(summary.contains("logs"));
    assert!(summary.contains("By rule:"));
    assert!(summary.contains("swift/force-try"));
    assert!(summary.contains("logs/empty-message"));
}
