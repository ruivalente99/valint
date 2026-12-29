use serde_json::Value;
use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};
use valint::baseline::Baseline;
use valint::cache::{check_with_cache, fnv1a64, LintCache, CACHE_FILE_NAME};
use valint::git_diff::{git_changed_swift_files, xcode_script_input_files_from};
use valint::{
    format_diagnostics, Category, CheckOptions, Diagnostic, OutputFormat, Severity, ValintEngine,
    ALL_RULES,
};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("valint-dx-{}-{}-{}", name, std::process::id(), n));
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

fn valint_bin() -> &'static str {
    env!("CARGO_BIN_EXE_valint")
}

fn run_git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("git must be installed");
    assert!(status.success(), "git {:?} failed", args);
}

#[test]
fn sarif_2_1_0_output_structure() {
    let root = Path::new("/tmp/valint-sarif-project");
    let diags = vec![
        Diagnostic::new(
            root.join("Sources/App.swift"),
            12,
            5,
            "swift/force-try",
            Category::Swift,
            Severity::Error,
            "avoid try!",
        )
        .with_hint("Use do/catch instead"),
        Diagnostic::new(
            root.join("Sources/View.swift"),
            0,
            0,
            "design/raw-tint",
            Category::Design,
            Severity::Warning,
            "raw opacity",
        ),
        Diagnostic::new(
            root.join("Sources/Notes.swift"),
            4,
            1,
            "swift/todo-comment",
            Category::Swift,
            Severity::Info,
            "TODO item",
        ),
        Diagnostic::new(
            root.join("Sources/Ignored.swift"),
            1,
            1,
            "i18n/orphan-key",
            Category::I18n,
            Severity::Off,
            "should be omitted",
        ),
    ];

    assert_eq!(OutputFormat::parse("sarif"), Some(OutputFormat::Sarif));
    assert_eq!(OutputFormat::parse("SARIF"), Some(OutputFormat::Sarif));

    let raw = format_diagnostics(
        &diags,
        OutputFormat::Sarif,
        root,
        4,
        Duration::from_millis(9),
    );
    let json: Value = serde_json::from_str(&raw).expect("valid SARIF JSON");

    assert_eq!(json["version"], "2.1.0");
    assert!(json["$schema"].as_str().unwrap().contains("sarif-2.1.0"));

    let run = &json["runs"][0];
    let driver = &run["tool"]["driver"];
    assert_eq!(driver["name"], "valint");
    assert_eq!(driver["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(driver["rules"].as_array().unwrap().len(), ALL_RULES.len());

    let results = run["results"].as_array().unwrap();
    assert_eq!(results.len(), 3, "Severity::Off must be excluded");

    assert_eq!(results[0]["ruleId"], "swift/force-try");
    assert_eq!(results[0]["level"], "error");
    assert_eq!(results[0]["message"]["text"], "avoid try!");
    assert_eq!(
        results[0]["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
        "Sources/App.swift"
    );
    assert_eq!(
        results[0]["locations"][0]["physicalLocation"]["region"]["startLine"],
        12
    );
    assert_eq!(
        results[0]["locations"][0]["physicalLocation"]["region"]["startColumn"],
        5
    );
    assert_eq!(results[0]["properties"]["hint"], "Use do/catch instead");

    assert_eq!(results[1]["ruleId"], "design/raw-tint");
    assert_eq!(results[1]["level"], "warning");
    assert_eq!(
        results[1]["locations"][0]["physicalLocation"]["region"]["startLine"], 1,
        "SARIF startLine must be >= 1"
    );
    assert_eq!(
        results[1]["locations"][0]["physicalLocation"]["region"]["startColumn"], 1,
        "SARIF startColumn must be >= 1"
    );

    assert_eq!(results[2]["ruleId"], "swift/todo-comment");
    assert_eq!(results[2]["level"], "note");
}

fn strip_ansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            for esc in chars.by_ref() {
                if esc == 'm' {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[test]
fn cli_renders_hints_and_keeps_summary_intact() {
    let root = Path::new("/tmp/valint-hints");
    let diags = vec![
        Diagnostic::new(
            root.join("Sources/Theme.swift"),
            8,
            15,
            "design/raw-tint",
            Category::Design,
            Severity::Error,
            "raw .opacity(0.15) in tint band",
        )
        .with_hint("Use Color.accentTint instead"),
        Diagnostic::new(
            root.join("Sources/NoHint.swift"),
            2,
            1,
            "swift/force-try",
            Category::Swift,
            Severity::Error,
            "avoid try!",
        ),
    ];

    let rendered = strip_ansi(&format_diagnostics(
        &diags,
        OutputFormat::Cli,
        root,
        2,
        Duration::from_millis(7),
    ));
    assert!(rendered.contains("FAIL Sources/Theme.swift:8:15 [design/raw-tint] raw .opacity(0.15) in tint band\n  hint: Use Color.accentTint instead\n"));
    assert!(rendered.contains("FAIL Sources/NoHint.swift:2:1 [swift/force-try] avoid try!\nvalint: 2 errors, 0 warnings, 0 info (2 files in 7ms)\n"));
}

#[test]
fn baseline_roundtrip_line_shift_and_multiplicity() {
    let root = temp_dir("baseline");
    let baseline_path = root.join(".valint-baseline.json");

    let initial = vec![
        Diagnostic::new(
            root.join("Sources/A.swift"),
            10,
            1,
            "swift/force-try",
            Category::Swift,
            Severity::Error,
            "avoid try!",
        ),
        Diagnostic::new(
            root.join("Sources/A.swift"),
            20,
            1,
            "swift/force-try",
            Category::Swift,
            Severity::Error,
            "avoid try!",
        ),
        Diagnostic::new(
            root.join("Sources/B.swift"),
            5,
            1,
            "logs/raw-print",
            Category::Logs,
            Severity::Error,
            "raw print()",
        ),
    ];

    let baseline = Baseline::from_diagnostics(&root, &initial);
    assert_eq!(baseline.total_count(), 3);
    assert!(!baseline.is_empty());
    baseline.save(&baseline_path).unwrap();

    let loaded = Baseline::load(&baseline_path).unwrap();
    assert_eq!(loaded, baseline);

    // Same findings shifted to new lines should still be suppressed;
    // a 3rd identical force-try in A.swift MUST be reported.
    let updated = vec![
        Diagnostic::new(
            root.join("Sources/A.swift"),
            15,
            1,
            "swift/force-try",
            Category::Swift,
            Severity::Error,
            "avoid try!",
        ),
        Diagnostic::new(
            root.join("Sources/A.swift"),
            35,
            1,
            "swift/force-try",
            Category::Swift,
            Severity::Error,
            "avoid try!",
        ),
        Diagnostic::new(
            root.join("Sources/A.swift"),
            99,
            1,
            "swift/force-try",
            Category::Swift,
            Severity::Error,
            "avoid try!",
        ),
        Diagnostic::new(
            root.join("Sources/B.swift"),
            42,
            3,
            "logs/raw-print",
            Category::Logs,
            Severity::Error,
            "raw print()",
        ),
        Diagnostic::new(
            root.join("Sources/C.swift"),
            1,
            1,
            "swift/force-cast",
            Category::Swift,
            Severity::Error,
            "avoid as!",
        ),
    ];

    let (remaining, suppressed) = loaded.filter(&root, &updated);
    assert_eq!(suppressed, 3);
    assert_eq!(remaining.len(), 2);
    assert_eq!(remaining[0].line, 99);
    assert_eq!(remaining[0].rule, "swift/force-try");
    assert_eq!(remaining[1].rule, "swift/force-cast");

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cache_hits_partial_dirty_and_invalidation() {
    let root = temp_dir("cache");
    let cache_path = root.join(CACHE_FILE_NAME);
    write_file(
        &root,
        ".valintconfig",
        r#"
[project]
sources = ["Sources"]
"#,
    );
    write_file(
        &root,
        "Sources/A.swift",
        "func a() { let _ = try! decode() }\n",
    );
    write_file(&root, "Sources/B.swift", "func b() { let ok = 1 }\n");

    let engine = ValintEngine::from_root(&root, None).unwrap();
    let opts = CheckOptions::default().with_only([Category::Swift]);

    // 1. Cold cache: all misses, invalidated = true
    let (r1, s1) = check_with_cache(&engine, &opts, &cache_path).unwrap();
    assert!(s1.invalidated);
    assert_eq!(s1.hits, 0);
    assert_eq!(s1.misses, 2);
    assert_eq!(r1.files_scanned, 2);
    assert_eq!(
        r1.diagnostics
            .iter()
            .filter(|d| d.rule == "swift/force-try")
            .count(),
        1
    );
    assert!(cache_path.is_file());

    // 2. Warm cache: all hits, identical diagnostics
    let (r2, s2) = check_with_cache(&engine, &opts, &cache_path).unwrap();
    assert!(!s2.invalidated);
    assert_eq!(s2.hits, 2);
    assert_eq!(s2.misses, 0);
    assert_eq!(r2.diagnostics, r1.diagnostics);

    // 3. Modify only B.swift: A hits, B misses
    let new_b = "func b() { let _ = x as! String }\n";
    fs::write(root.join("Sources/B.swift"), new_b).unwrap();
    // Bump mtime explicitly to guarantee filesystem detects change even on coarse clocks
    let file_b = fs::File::open(root.join("Sources/B.swift")).unwrap();
    let future = SystemTime::now() + Duration::from_secs(2);
    let _ = file_b.set_modified(future);
    drop(file_b);

    let (r3, s3) = check_with_cache(&engine, &opts, &cache_path).unwrap();
    assert!(!s3.invalidated);
    assert_eq!(s3.hits, 1);
    assert_eq!(s3.misses, 1);
    assert_eq!(r3.files_scanned, 2);
    assert!(r3
        .diagnostics
        .iter()
        .any(|d| d.rule == "swift/force-try" && d.path.ends_with("Sources/A.swift")));
    assert!(r3
        .diagnostics
        .iter()
        .any(|d| d.rule == "swift/force-cast" && d.path.ends_with("Sources/B.swift")));

    // 4. Rewriting B.swift with identical bytes but newer mtime hits via content hash
    let file_b = fs::File::open(root.join("Sources/B.swift")).unwrap();
    let _ = file_b.set_modified(SystemTime::now() + Duration::from_secs(5));
    drop(file_b);
    let (r4, s4) = check_with_cache(&engine, &opts, &cache_path).unwrap();
    assert!(!s4.invalidated);
    assert_eq!(s4.hits, 2);
    assert_eq!(s4.misses, 0);
    assert_eq!(r4.diagnostics, r3.diagnostics);

    // 5. Changing .valintconfig invalidates the entire cache
    write_file(
        &root,
        ".valintconfig",
        r#"
[project]
sources = ["Sources"]

[rules]
"swift/force-try" = "off"
"#,
    );
    let engine2 = ValintEngine::from_root(&root, None).unwrap();
    let (r5, s5) = check_with_cache(&engine2, &opts, &cache_path).unwrap();
    assert!(s5.invalidated);
    assert_eq!(s5.hits, 0);
    assert_eq!(s5.misses, 2);
    assert!(r5.diagnostics.iter().all(|d| d.rule != "swift/force-try"));
    assert!(r5.diagnostics.iter().any(|d| d.rule == "swift/force-cast"));

    // 6. Corrupted cache file rebuilds gracefully instead of failing
    fs::write(&cache_path, "{ not valid json").unwrap();
    let (r6, s6) = check_with_cache(&engine2, &opts, &cache_path).unwrap();
    assert!(s6.invalidated);
    assert_eq!(r6.diagnostics, r5.diagnostics);

    // Verify helper exports
    assert_ne!(fnv1a64(b"abc"), fnv1a64(b"abd"));
    assert!(LintCache::load(&cache_path).is_ok());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cache_preserves_i18n_global_diagnostics_and_invalidates_on_catalog_edit() {
    let root = temp_dir("cache-i18n");
    let cache_path = root.join(CACHE_FILE_NAME);
    write_file(
        &root,
        ".valintconfig",
        r#"
[project]
sources = ["Sources"]

[i18n]
languages = ["en", "pt"]
[[i18n.catalogs]]
path = "Resources/Localizable.xcstrings"
"#,
    );
    write_file(&root, "Sources/App.swift", "let x = \"hello\"\n");
    write_file(
        &root,
        "Resources/Localizable.xcstrings",
        r#"{
  "sourceLanguage" : "en",
  "strings" : {
    "hello" : {
      "localizations" : {
        "en" : { "stringUnit" : { "state" : "translated", "value" : "Hello" } }
      }
    }
  },
  "version" : "1.0"
}"#,
    );

    let engine = ValintEngine::from_root(&root, None).unwrap();
    let opts = CheckOptions::default().with_only([Category::I18n]);

    let (r1, s1) = check_with_cache(&engine, &opts, &cache_path).unwrap();
    assert!(s1.invalidated);
    assert!(r1
        .diagnostics
        .iter()
        .any(|d| d.rule == "i18n/missing-translation"));

    // Warm hit must preserve catalog diagnostics even though they don't point to a Swift file
    let (r2, s2) = check_with_cache(&engine, &opts, &cache_path).unwrap();
    assert!(!s2.invalidated);
    assert_eq!(s2.hits, 1);
    assert_eq!(r2.diagnostics, r1.diagnostics);

    // Fix catalog -> invalidates cache and clears diagnostic
    write_file(
        &root,
        "Resources/Localizable.xcstrings",
        r#"{
  "sourceLanguage" : "en",
  "strings" : {
    "hello" : {
      "localizations" : {
        "en" : { "stringUnit" : { "state" : "translated", "value" : "Hello" } },
        "pt" : { "stringUnit" : { "state" : "translated", "value" : "Olá" } }
      }
    }
  },
  "version" : "1.0"
}"#,
    );
    let (r3, s3) = check_with_cache(&engine, &opts, &cache_path).unwrap();
    assert!(s3.invalidated);
    assert!(r3.diagnostics.is_empty());

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn xcode_script_input_files_parses_files_and_xcfilelist() {
    let root = temp_dir("xcode-inputs");
    let list_path = root.join("inputs.xcfilelist");
    write_file(
        &root,
        "inputs.xcfilelist",
        &format!(
            "# comment\n\n{}/Sources/FromList.swift\nSources/RelList.swift\nResources/Info.plist\n",
            root.display()
        ),
    );

    let mut env = HashMap::new();
    env.insert("SCRIPT_INPUT_FILE_COUNT".to_string(), "3".to_string());
    env.insert(
        "SCRIPT_INPUT_FILE_0".to_string(),
        root.join("Sources/Direct.swift")
            .to_string_lossy()
            .to_string(),
    );
    env.insert(
        "SCRIPT_INPUT_FILE_1".to_string(),
        "Sources/Relative.swift".to_string(),
    );
    env.insert(
        "SCRIPT_INPUT_FILE_2".to_string(),
        "Resources/Assets.xcassets".to_string(),
    );
    env.insert("SCRIPT_INPUT_FILE_LIST_COUNT".to_string(), "1".to_string());
    env.insert(
        "SCRIPT_INPUT_FILE_LIST_0".to_string(),
        list_path.to_string_lossy().to_string(),
    );

    let files = xcode_script_input_files_from(&root, |k| env.get(k).cloned());
    assert_eq!(
        files,
        vec![
            "Sources/Direct.swift",
            "Sources/FromList.swift",
            "Sources/RelList.swift",
            "Sources/Relative.swift",
        ]
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn git_changed_and_since_in_temp_repo() {
    let root = temp_dir("git-diff");
    write_file(&root, "Sources/Clean.swift", "let clean = 1\n");
    write_file(&root, "Sources/Modified.swift", "let modified = 1\n");
    write_file(&root, "README.md", "hello\n");

    run_git(&root, &["init", "-b", "main"]);
    run_git(&root, &["config", "user.email", "test@example.com"]);
    run_git(&root, &["config", "user.name", "Valint Test"]);
    run_git(&root, &["add", "."]);
    run_git(&root, &["commit", "-m", "initial"]);
    run_git(&root, &["tag", "v0"]);

    // Modify one tracked file, add an untracked Swift file inside a new subdir, and add a non-Swift file
    write_file(&root, "Sources/Modified.swift", "let _ = try! decode()\n");
    write_file(
        &root,
        "Sources/NewDir/Added.swift",
        "let _ = x as! String\n",
    );
    write_file(&root, "notes.txt", "ignored\n");

    let changed = git_changed_swift_files(&root, None).unwrap();
    assert_eq!(
        changed,
        vec!["Sources/Modified.swift", "Sources/NewDir/Added.swift"]
    );

    // Stage and commit Modified.swift and Added.swift, then test --since v0
    run_git(
        &root,
        &[
            "add",
            "Sources/Modified.swift",
            "Sources/NewDir/Added.swift",
        ],
    );
    run_git(&root, &["commit", "-m", "changes"]);

    assert!(git_changed_swift_files(&root, None).unwrap().is_empty());
    let since_v0 = git_changed_swift_files(&root, Some("v0")).unwrap();
    assert_eq!(
        since_v0,
        vec!["Sources/Modified.swift", "Sources/NewDir/Added.swift"]
    );

    // Exercise CLI --since v0 --only swift --format json
    let output = Command::new(valint_bin())
        .args([
            "check",
            "--root",
            root.to_str().unwrap(),
            "--only",
            "swift",
            "--since",
            "v0",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["files_scanned"], 2);
    assert_eq!(json["diagnostics"].as_array().unwrap().len(), 2);

    // Exercise CLI --changed when working tree is clean -> 0 files, exit 0
    let clean_out = Command::new(valint_bin())
        .args([
            "check",
            "--root",
            root.to_str().unwrap(),
            "--only",
            "swift",
            "--changed",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(clean_out.status.code(), Some(0));
    let clean_json: Value = serde_json::from_slice(&clean_out.stdout).unwrap();
    assert_eq!(clean_json["files_scanned"], 0);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cli_baseline_cache_jobs_sarif_and_stdin() {
    let root = temp_dir("cli-dx");
    write_file(
        &root,
        "Sources/App.swift",
        "func run() { let _ = try! risky() }\n",
    );
    let baseline_path = root.join("baseline.json");
    let cache_path = root.join("custom.valintcache");

    // 1. --write-baseline exits 0 even with errors
    let wb = Command::new(valint_bin())
        .args([
            "check",
            "--root",
            root.to_str().unwrap(),
            "--only",
            "swift",
            "--jobs",
            "2",
            "--cache-path",
            cache_path.to_str().unwrap(),
            "--write-baseline",
            baseline_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert_eq!(wb.status.code(), Some(0));
    assert!(baseline_path.is_file());
    assert!(cache_path.is_file());

    // 2. --baseline suppresses recorded error and exits 0
    let bl = Command::new(valint_bin())
        .args([
            "check",
            "--root",
            root.to_str().unwrap(),
            "--only",
            "swift",
            "--baseline",
            baseline_path.to_str().unwrap(),
            "--format",
            "sarif",
        ])
        .output()
        .unwrap();
    assert_eq!(bl.status.code(), Some(0));
    let sarif: Value = serde_json::from_slice(&bl.stdout).unwrap();
    assert_eq!(sarif["version"], "2.1.0");
    assert_eq!(sarif["runs"][0]["results"].as_array().unwrap().len(), 0);

    // 3. --stdin with --stdin-filename
    let mut child = Command::new(valint_bin())
        .args([
            "check",
            "--root",
            root.to_str().unwrap(),
            "--only",
            "swift",
            "--stdin",
            "--stdin-filename",
            "Sources/Virtual.swift",
            "--format",
            "sarif",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"func v() { let _ = foo as! Int }\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let stdin_sarif: Value = serde_json::from_slice(&out.stdout).unwrap();
    let res = &stdin_sarif["runs"][0]["results"][0];
    assert_eq!(res["ruleId"], "swift/force-cast");
    assert_eq!(
        res["locations"][0]["physicalLocation"]["artifactLocation"]["uri"],
        "Sources/Virtual.swift"
    );

    // 4. --jobs 0 rejected with exit code 2
    let bad_jobs = Command::new(valint_bin())
        .args(["check", "--root", root.to_str().unwrap(), "--jobs", "0"])
        .output()
        .unwrap();
    assert_eq!(bad_jobs.status.code(), Some(2));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cache_cold_partial_run_does_not_poison_full_run_global_diagnostics() {
    let root = temp_dir("cache-partial-poison");
    let cache_path = root.join(CACHE_FILE_NAME);
    write_file(
        &root,
        ".valintconfig",
        r#"
[project]
sources = ["Sources"]

[i18n]
languages = ["en", "pt"]
[[i18n.catalogs]]
path = "Resources/Localizable.xcstrings"
"#,
    );
    write_file(&root, "Sources/App.swift", "let x = \"hello\"\n");
    write_file(
        &root,
        "Resources/Localizable.xcstrings",
        r#"{
  "sourceLanguage" : "en",
  "strings" : {
    "hello" : {
      "localizations" : {
        "en" : { "stringUnit" : { "state" : "translated", "value" : "Hello" } }
      }
    }
  },
  "version" : "1.0"
}"#,
    );

    let engine = ValintEngine::from_root(&root, None).unwrap();

    // First run on a cold cache is partial (extra_paths non-empty)
    let partial_opts = CheckOptions::default()
        .with_only([Category::I18n])
        .with_extra_paths(["Sources/App.swift"]);
    let (_partial_rep, partial_stats) =
        check_with_cache(&engine, &partial_opts, &cache_path).unwrap();
    assert!(partial_stats.invalidated);
    let saved = LintCache::load(&cache_path).unwrap();
    assert!(!saved.has_global_diagnostics);

    // Subsequent full run must NOT drop catalog diagnostics even though App.swift hits cache
    let full_opts = CheckOptions::default().with_only([Category::I18n]);
    let (full_rep, full_stats) = check_with_cache(&engine, &full_opts, &cache_path).unwrap();
    assert!(!full_stats.invalidated);
    assert!(
        full_rep
            .diagnostics
            .iter()
            .any(|d| d.rule == "i18n/missing-translation"),
        "full run must preserve catalog diagnostics after cold partial run"
    );
    let saved_after = LintCache::load(&cache_path).unwrap();
    assert!(saved_after.has_global_diagnostics);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cache_deleting_swift_file_refreshes_cross_file_i18n_diagnostics() {
    let root = temp_dir("cache-delete-refresh");
    let cache_path = root.join(CACHE_FILE_NAME);
    write_file(
        &root,
        ".valintconfig",
        r#"
[project]
sources = ["Sources"]

[rules]
"i18n/orphan-key" = "warning"

[i18n]
languages = ["en"]
[[i18n.catalogs]]
path = "Resources/Localizable.xcstrings"
check_orphans = true
"#,
    );
    write_file(&root, "Sources/Keep.swift", "let k = \"kept\"\n");
    write_file(&root, "Sources/Drop.swift", "let d = \"dropped\"\n");
    write_file(
        &root,
        "Resources/Localizable.xcstrings",
        r#"{
  "sourceLanguage" : "en",
  "strings" : {
    "kept" : {
      "localizations" : {
        "en" : { "stringUnit" : { "state" : "translated", "value" : "Kept" } }
      }
    },
    "dropped" : {
      "localizations" : {
        "en" : { "stringUnit" : { "state" : "translated", "value" : "Dropped" } }
      }
    }
  },
  "version" : "1.0"
}"#,
    );

    let engine = ValintEngine::from_root(&root, None).unwrap();
    let opts = CheckOptions::default().with_only([Category::I18n]);

    // Warm run: both keys referenced, no orphans
    let (r1, _s1) = check_with_cache(&engine, &opts, &cache_path).unwrap();
    assert!(r1.diagnostics.iter().all(|d| d.rule != "i18n/orphan-key"));

    // Delete Drop.swift without modifying Keep.swift -> must refresh i18n and report orphan
    fs::remove_file(root.join("Sources/Drop.swift")).unwrap();
    let (r2, s2) = check_with_cache(&engine, &opts, &cache_path).unwrap();
    assert_eq!(s2.hits, 1);
    assert_eq!(s2.misses, 0);
    assert!(
        r2.diagnostics
            .iter()
            .any(|d| d.rule == "i18n/orphan-key" && d.message.contains("dropped")),
        "deleting a Swift file must trigger i18n cross-file refresh"
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn cli_stdin_without_filename_and_combined_changed_since() {
    let root = temp_dir("cli-stdin-and-git-union");
    write_file(
        &root,
        ".valintconfig",
        r#"
[project]
sources = ["Sources"]
"#,
    );
    write_file(&root, "Sources/Base.swift", "let base = 1\n");

    // 1. --stdin without --stdin-filename must still lint despite sources = ["Sources"]
    let mut child = Command::new(valint_bin())
        .args([
            "check",
            "--root",
            root.to_str().unwrap(),
            "--only",
            "swift",
            "--stdin",
            "--format",
            "json",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"func s() { let _ = try! oops() }\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    let json: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(json["files_scanned"], 1);
    assert_eq!(json["diagnostics"][0]["rule"], "swift/force-try");
    assert!(json["diagnostics"][0]["path"]
        .as_str()
        .unwrap()
        .ends_with("stdin.swift"));

    // 2. --changed + --since together must union committed diff and untracked files
    run_git(&root, &["init", "-b", "main"]);
    run_git(&root, &["config", "user.email", "test@example.com"]);
    run_git(&root, &["config", "user.name", "Valint Test"]);
    run_git(&root, &["add", "."]);
    run_git(&root, &["commit", "-m", "initial"]);
    run_git(&root, &["tag", "base"]);

    write_file(&root, "Sources/Committed.swift", "let _ = try! a()\n");
    run_git(&root, &["add", "Sources/Committed.swift"]);
    run_git(&root, &["commit", "-m", "committed change"]);

    write_file(&root, "Sources/Untracked.swift", "let _ = b as! Int\n");

    let union_out = Command::new(valint_bin())
        .args([
            "check",
            "--root",
            root.to_str().unwrap(),
            "--only",
            "swift",
            "--changed",
            "--since",
            "base",
            "--format",
            "json",
        ])
        .output()
        .unwrap();
    assert_eq!(union_out.status.code(), Some(1));
    let union_json: Value = serde_json::from_slice(&union_out.stdout).unwrap();
    assert_eq!(union_json["files_scanned"], 2);
    assert_eq!(union_json["diagnostics"].as_array().unwrap().len(), 2);

    let _ = fs::remove_dir_all(&root);
}
