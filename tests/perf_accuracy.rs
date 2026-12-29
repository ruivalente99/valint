use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use valint::lexer::{lex_swift, SwiftFile};
use valint::{Category, CheckOptions, Config, ValintEngine};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "valint-perf-acc-{}-{}-{}",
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
fn design_ignores_patterns_inside_string_and_regex_literals() {
    let mut config = Config::default();
    config.project.sources = vec!["App".to_string()];
    config.design.paths = vec!["App".to_string()];
    config.design.system_colors_paths = vec!["App".to_string()];
    config.design.tint_band = Some([0.14, 0.19]);
    config.design.prominent_requires_tint = true;
    config.design.forbid_raw_hex_colors = true;

    let engine = ValintEngine::from_config(PathBuf::from("."), config);
    let opts = CheckOptions::default().with_only([Category::Design]);

    let clean_strings_src = r##"import SwiftUI
struct DocExamples {
    let s1 = "VStack(spacing: 12)"
    let s2 = ".padding(16)"
    let s3 = "Color(hex: \"#fff\")"
    let s4 = #"Color(hex: "#fff")"#
    let s5 = ".opacity(0.16)"
    let s6 = ".foregroundStyle(.secondary)"
    let s7 = ".system(size: 14)"
    let s8 = ".cornerRadius(10)"
    let s9 = ".buttonStyle(.borderedProminent)"
    let re = /\.padding\(16\)/
    let multi = """
        VStack(spacing: 24)
        .padding(12)
        Color(hex: "#123456")
        """
}
"##;

    let clean_report = engine.check_source(
        Path::new("App/DocExamples.swift"),
        clean_strings_src.to_string(),
        &opts,
    );
    assert!(
        clean_report.diagnostics.is_empty(),
        "expected zero design diagnostics for patterns inside strings/regexes, got: {:?}",
        clean_report.diagnostics
    );

    // Real code alongside strings (including UTF-8 string before real modifier) must still be caught
    let real_src = r##"import SwiftUI
struct RealViolations: View {
    var body: some View {
        VStack(spacing: 12) {
            Text("Olá, mundo!").padding(16)
            Color(hex: "#FF0000")
        }
    }
}
"##;
    let real_report = engine.check_source(
        Path::new("App/RealViolations.swift"),
        real_src.to_string(),
        &opts,
    );
    let rules: Vec<&str> = real_report
        .diagnostics
        .iter()
        .map(|d| d.rule.as_str())
        .collect();
    assert_eq!(
        rules,
        vec![
            "design/raw-spacing",
            "design/raw-padding",
            "design/raw-color-literal",
        ],
        "unexpected diagnostics: {:?}",
        real_report.diagnostics
    );
}

#[test]
fn logs_handles_nested_interpolations_raw_and_multiline_strings() {
    let mut config = Config::default();
    config.project.sources = vec!["App".to_string()];
    config.logs.paths = vec!["App".to_string()];
    config.logs.logger_patterns = vec![r"AppLog\.\w+\.\w+".to_string(), r"Logger\(".to_string()];
    config.logs.log_language = Some("en".to_string());
    config.logs.forbid_raw_print = true;
    config.logs.require_privacy_for_sensitive = true;
    config.logs.forbid_empty_log = true;

    let engine = ValintEngine::from_config(PathBuf::from("."), config);
    let opts = CheckOptions::default().with_only([Category::Logs]);

    let src = r##"import OSLog
func logSamples(userToken: String, apiKey: String, password: String, safe: String, count: Int) {
    // Line 3: nested parens inside interpolation must be detected
    AppLog.auth.info("user token: \(userToken.prefix(4))")
    // Line 5: nested parens with privacy: .private must NOT be flagged
    AppLog.auth.info("user token: \(userToken.prefix(4), privacy: .private)")
    // Line 7: mixed privacy - second interpolation lacks .private and must be flagged
    AppLog.auth.info("safe: \(safe, privacy: .private) key: \(apiKey.prefix(2))")
    // Line 9: raw string literal \(userToken) is NOT an interpolation in Swift
    AppLog.auth.info(#"literal \(userToken) is plain text"#)
    // Line 11: raw string WITH raw interpolation \#(...) MUST be flagged
    AppLog.auth.info(#"raw token: \#(userToken.prefix(4))"#)
    // Line 13: raw string non-English MUST be flagged
    AppLog.auth.info(#"Erro ao carregar dados"#)
    // Line 15: raw empty string MUST be flagged
    AppLog.auth.info(#""#)
    // Line 17: interpolation-only string is NOT empty
    AppLog.auth.info("\(count)")
    // Line 19: multiline string with nested interpolation
    AppLog.auth.info("""
        multiline token: \(userToken.prefix(4))
        """)
    // Line 23: multiline string with non-English copy
    AppLog.auth.info("""
        Erro ao guardar ficheiro
        """)
    // Line 27: multi-line logger call with argument on next line
    AppLog.auth.info(
        "secret: \(password.count)"
    )
}
"##;

    let report = engine.check_source(Path::new("App/Logs.swift"), src.to_string(), &opts);
    let pairs: Vec<(usize, &str)> = report
        .diagnostics
        .iter()
        .map(|d| (d.line, d.rule.as_str()))
        .collect();

    assert_eq!(
        pairs,
        vec![
            (4, "logs/sensitive-interpolation"),
            (8, "logs/sensitive-interpolation"),
            (12, "logs/sensitive-interpolation"),
            (14, "logs/non-english"),
            (16, "logs/empty-message"),
            (21, "logs/sensitive-interpolation"),
            (24, "logs/non-english"),
            (29, "logs/sensitive-interpolation"),
        ],
        "unexpected log diagnostics: {:?}",
        report.diagnostics
    );
}

#[test]
fn check_source_runs_enabled_per_file_checkers_in_memory() {
    let root = temp_dir("check-source");
    write_file(
        &root,
        "App/Localizable.xcstrings",
        r#"{
  "sourceLanguage" : "en",
  "strings" : {
    "Save" : {
      "localizations" : {
        "en" : { "stringUnit" : { "state" : "translated", "value" : "Save" } }
      }
    }
  },
  "version" : "1.0"
}"#,
    );

    let mut config = Config::default();
    config.project.sources = vec!["App".to_string()];
    config.design.paths = vec!["App".to_string()];
    config.strings.ui_paths = vec!["App".to_string()];
    config.strings.comment_paths = vec!["App".to_string()];
    config.i18n.catalogs.push(valint::config::CatalogConfig {
        path: "App/Localizable.xcstrings".to_string(),
        check_stale: false,
        check_orphans: false,
    });

    let engine = ValintEngine::from_config(root.clone(), config);
    let src = r#"import SwiftUI
struct InMemView: View {
    var body: some View {
        VStack(spacing: 12) {
            Text("Save")
            Text("Hardcoded Copy")
            let _ = try! work()
            print("debug")
        }
    }
}
"#;

    let full = engine.check_source(
        &root.join("App/InMemView.swift"),
        src.to_string(),
        &CheckOptions::default(),
    );
    assert_eq!(full.files_scanned, 1);
    let rules: Vec<&str> = full.diagnostics.iter().map(|d| d.rule.as_str()).collect();
    assert!(rules.contains(&"design/raw-spacing"), "got: {:?}", rules);
    assert!(
        rules.contains(&"strings/unlocalized-label"),
        "got: {:?}",
        rules
    );
    assert!(rules.contains(&"swift/force-try"), "got: {:?}", rules);
    assert!(rules.contains(&"logs/raw-print"), "got: {:?}", rules);
    // "Save" is in catalog, so it must not be flagged
    assert!(
        !full
            .diagnostics
            .iter()
            .any(|d| d.rule == "strings/unlocalized-label" && d.message.contains("Save")),
        "catalog key Save should not be flagged: {:?}",
        full.diagnostics
    );

    // Respects CheckOptions::with_only
    let swift_only = engine.check_source(
        Path::new("App/InMemView.swift"),
        src.to_string(),
        &CheckOptions::default().with_only([Category::Swift]),
    );
    assert_eq!(swift_only.files_scanned, 1);
    assert!(swift_only
        .diagnostics
        .iter()
        .all(|d| d.category == Category::Swift));
    assert_eq!(swift_only.diagnostics.len(), 1);
    assert_eq!(swift_only.diagnostics[0].rule, "swift/force-try");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn parallel_streaming_check_is_deterministic_across_repeated_runs() {
    let root = temp_dir("determinism");
    write_file(
        &root,
        ".valintconfig",
        r#"
[project]
sources = ["App"]
tests = ["Tests"]

[design]
paths = ["App"]

[i18n]
languages = ["en"]
[[i18n.catalogs]]
path = "App/Localizable.xcstrings"
check_stale = true
check_orphans = true

[strings]
ui_paths = ["App"]
comment_paths = ["App"]

[logs]
forbid_raw_print = true

[numbers]
paths = ["App"]

[rules]
"i18n/orphan-key" = "warning"
"#,
    );

    write_file(
        &root,
        "App/Localizable.xcstrings",
        r#"{
  "sourceLanguage" : "en",
  "strings" : {
    "LiveKey" : {
      "extractionState" : "stale",
      "localizations" : {
        "en" : { "stringUnit" : { "state" : "translated", "value" : "LiveKey" } }
      }
    },
    "OrphanKey" : {
      "localizations" : {
        "en" : { "stringUnit" : { "state" : "translated", "value" : "OrphanKey" } }
      }
    }
  },
  "version" : "1.0"
}"#,
    );

    for i in 0..64 {
        let content = format!(
            r#"import SwiftUI
struct View{i}: View {{
    var body: some View {{
        VStack(spacing: {sp}) {{
            Text("LiveKey")
            Text("Unlocalized label {i}")
            let _ = try! compute({magic})
            print("msg {i}")
        }}
    }}
}}
"#,
            i = i,
            sp = 10 + (i % 7),
            magic = 42 + i
        );
        write_file(
            &root,
            &format!("App/Sub{}/View{:03}.swift", i % 4, i),
            &content,
        );
    }

    let engine = ValintEngine::from_root(&root, None).unwrap();
    let baseline = engine.check(&CheckOptions::default());
    assert_eq!(baseline.files_scanned, 64);

    let baseline_sig: Vec<(PathBuf, usize, usize, String, String)> = baseline
        .diagnostics
        .iter()
        .map(|d| {
            (
                d.path.clone(),
                d.line,
                d.col,
                d.rule.clone(),
                d.message.clone(),
            )
        })
        .collect();

    // Verify i18n stale-live-key and orphan-key were accurately detected via streaming
    assert!(
        baseline
            .diagnostics
            .iter()
            .any(|d| d.rule == "i18n/stale-live-key" && d.message.contains("LiveKey")),
        "expected stale-live-key for LiveKey"
    );
    assert!(
        baseline
            .diagnostics
            .iter()
            .any(|d| d.rule == "i18n/orphan-key" && d.message.contains("OrphanKey")),
        "expected orphan-key for OrphanKey"
    );

    // Verify exact ordering across 5 parallel runs
    for run in 0..5 {
        let rep = engine.check(&CheckOptions::default());
        assert_eq!(rep.files_scanned, 64);
        let sig: Vec<(PathBuf, usize, usize, String, String)> = rep
            .diagnostics
            .iter()
            .map(|d| {
                (
                    d.path.clone(),
                    d.line,
                    d.col,
                    d.rule.clone(),
                    d.message.clone(),
                )
            })
            .collect();
        assert_eq!(
            sig, baseline_sig,
            "run {} diverged from baseline order",
            run
        );
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn lexer_handles_unicode_escapes_and_regex_edges_without_panicking() {
    let cases = [
        "let s = \"\\é\"",
        "let s = \"\\🚀\"",
        "let s = #\"\\#é\"#",
        "let s = \"\\u{feff}\"",
        "let s = \"\\\u{feff}\"",
        "let s = \"\\中\"",
        "let r = /\\é/",
        "let r = /\\日本語/",
        "let r = /\\",
        "let r = /\\\n/",
        "let s = \"unterminated\\",
    ];

    for (idx, src) in cases.iter().enumerate() {
        let toks = lex_swift(src);
        for tok in &toks {
            assert!(tok.start <= tok.end && tok.end <= src.len(), "case {idx}");
            assert!(src.is_char_boundary(tok.start), "case {idx}");
            assert!(src.is_char_boundary(tok.end), "case {idx}");
            assert!(tok.line >= 1 && tok.col >= 1, "case {idx}");
            let _ = tok.text(src);
        }
        let sf = SwiftFile::from_source(
            PathBuf::from(format!("case_{idx}.swift")),
            format!("case_{idx}.swift"),
            (*src).to_string(),
            &[],
            &[],
        );
        assert_eq!(sf.line_count(), src.lines().count());
    }
}
