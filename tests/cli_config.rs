use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use valint::config::{validate_config, Config};
use valint::config_ops::{
    apply_recommendations, get_config_key, recommend_config, set_category_enabled, set_config_key,
    set_rule_severity, unset_config_key, RecommendationImpact,
};
use valint::diagnostic::{Category, Severity};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "valint-cli-config-{}-{}-{}",
        name,
        std::process::id(),
        n
    ));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(base: &std::path::Path, rel: &str, content: &str) {
    let p = base.join(rel);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(p, content).unwrap();
}

#[test]
fn set_get_unset_preserves_comments_and_handles_all_types() {
    let initial = r#"# Top-level user comment
[project]
# Keep this note
sources = ["App"]
strict = false

[design]
enabled = true

[swift]
max_file_lines = 400
"#;

    let mut text = set_config_key(initial, "project.strict", "yes").unwrap();
    text = set_config_key(&text, "project.sources", "App, Widget").unwrap();
    text = set_config_key(&text, "project.tests", "[\"Tests\", \"UITests\"]").unwrap();
    text = set_config_key(&text, "swift.max_file_lines", "350").unwrap();
    text = set_config_key(&text, "strings.max_comment_lines", "5").unwrap();
    text = set_config_key(&text, "strings.comment_language", "en").unwrap();
    text = set_config_key(&text, "design.tint_band", "0.14, 0.19").unwrap();
    text = set_config_key(&text, "rules.swift/any-view", "error").unwrap();

    assert!(text.contains("# Top-level user comment"));
    assert!(text.contains("# Keep this note"));

    let cfg: Config = toml::from_str(&text).unwrap();
    assert!(cfg.project.strict);
    assert_eq!(cfg.project.sources, vec!["App", "Widget"]);
    assert_eq!(cfg.project.tests, vec!["Tests", "UITests"]);
    assert_eq!(cfg.swift.max_file_lines, 350);
    assert_eq!(cfg.strings.max_comment_lines, Some(5));
    assert_eq!(cfg.strings.comment_language.as_deref(), Some("en"));
    assert_eq!(cfg.design.tint_band, Some([0.14, 0.19]));
    assert_eq!(cfg.rules.get("swift/any-view"), Some(&Severity::Error));

    assert_eq!(get_config_key(&cfg, "project.strict").unwrap(), "true");
    assert_eq!(
        get_config_key(&cfg, "project.sources").unwrap(),
        r#"["App","Widget"]"#
    );
    assert_eq!(get_config_key(&cfg, "swift.max_file_lines").unwrap(), "350");
    assert_eq!(
        get_config_key(&cfg, "strings.max_comment_lines").unwrap(),
        "5"
    );
    assert_eq!(
        get_config_key(&cfg, "strings.comment_language").unwrap(),
        "en"
    );
    assert_eq!(
        get_config_key(&cfg, "design.tint_band").unwrap(),
        "[0.14, 0.19]"
    );
    assert_eq!(
        get_config_key(&cfg, "rules.swift/any-view").unwrap(),
        "error"
    );

    // Clear optional values via unset / sentinel
    text = unset_config_key(&text, "strings.max_comment_lines").unwrap();
    text = set_config_key(&text, "strings.comment_language", "none").unwrap();
    text = unset_config_key(&text, "design.tint_band").unwrap();
    text = unset_config_key(&text, "rules.swift/any-view").unwrap();
    let cfg2: Config = toml::from_str(&text).unwrap();
    assert_eq!(cfg2.strings.max_comment_lines, None);
    assert_eq!(cfg2.strings.comment_language, None);
    assert_eq!(cfg2.design.tint_band, None);
    assert!(!cfg2.rules.contains_key("swift/any-view"));
    assert!(text.contains("# Top-level user comment"));
}

#[test]
fn validation_errors_for_invalid_keys_and_values() {
    let base = "[project]\nsources = [\"App\"]\n";
    assert!(set_config_key(base, "nonexistent.key", "true").is_err());
    assert!(set_config_key(base, "project.strict", "maybe").is_err());
    assert!(set_config_key(base, "swift.max_file_lines", "-10").is_err());
    assert!(set_config_key(base, "design.tint_band", "0.5, 0.1").is_err());
    assert!(set_config_key(base, "design.tint_band", "0.5").is_err());
    assert!(set_rule_severity(base, "swift/does-not-exist", Some(Severity::Error)).is_err());
    assert!(unset_config_key(base, "unknown.key").is_err());
}

#[test]
fn set_rule_severity_and_category_enabled_interact_cleanly() {
    let base = r#"[project]
sources = ["App"]

[rules]
numbers = "off"

[numbers]
enabled = false
"#;

    let updated = set_rule_severity(base, "swift/any-view", Some(Severity::Error)).unwrap();
    let cfg: Config = toml::from_str(&updated).unwrap();
    assert_eq!(cfg.rules.get("swift/any-view"), Some(&Severity::Error));

    let reset = set_rule_severity(&updated, "swift/any-view", None).unwrap();
    let cfg_reset: Config = toml::from_str(&reset).unwrap();
    assert!(!cfg_reset.rules.contains_key("swift/any-view"));

    let reenabled = set_category_enabled(&reset, Category::Numbers, true).unwrap();
    let cfg_re: Config = toml::from_str(&reenabled).unwrap();
    assert!(cfg_re.numbers.enabled);
    assert!(cfg_re.is_category_enabled(Category::Numbers));
    assert!(!cfg_re.rules.contains_key("numbers"));
}

#[test]
fn recommend_config_for_swiftui_app_and_idempotency() {
    let root = temp_dir("swiftui-recs");
    write(
        &root,
        "App/ContentView.swift",
        "import SwiftUI\nstruct ContentView: View { var body: some View { EmptyView() } }\n",
    );
    write(&root, "Widget/Widget.swift", "import SwiftUI\n");
    write(&root, "Tests/AppTests.swift", "import Testing\n");
    write(
        &root,
        "App/Resources/Localizable.xcstrings",
        r#"{
  "sourceLanguage" : "en",
  "strings" : {
    "Save" : {
      "localizations" : {
        "en" : { "stringUnit" : { "state" : "translated", "value" : "Save" } },
        "pt" : { "stringUnit" : { "state" : "translated", "value" : "Guardar" } }
      }
    }
  },
  "version" : "1.0"
}"#,
    );
    write(&root, "project.yml", "name: Demo\n");

    let initial = r#"# User header comment
[project]
sources = ["App", "OldMissing"]
tests = []
strict = false

[design]
enabled = false

[a11y]
enabled = false

[i18n]
enabled = true
languages = ["en"]

[logs]
enabled = true
forbid_raw_print = false
require_privacy_for_sensitive = false

[swift]
enabled = true

[spec]
enabled = false
"#;
    let cfg: Config = toml::from_str(initial).unwrap();
    let recs = recommend_config(&root, &cfg);
    let ids: HashSet<&str> = recs.iter().map(|r| r.id.as_str()).collect();

    for expected in [
        "project/prune-missing-paths",
        "project/add-detected-sources",
        "project/add-detected-tests",
        "i18n/add-detected-catalogs",
        "i18n/sync-catalog-languages",
        "spec/wire-project-files",
        "swiftui/enable-ui-categories",
        "swift/elevate-any-view",
        "logs/harden-production-logging",
        "strings/enforce-english-code-copy",
        "project/enable-strict-mode",
    ] {
        assert!(
            ids.contains(expected),
            "expected recommendation `{}`; got {:?}",
            expected,
            ids
        );
    }

    // Ensure sorted by impact (High before Medium before Low)
    for pair in recs.windows(2) {
        assert!(pair[0].impact <= pair[1].impact);
    }

    let applied = apply_recommendations(initial, &recs).unwrap();
    assert!(applied.contains("# User header comment"));
    let updated_cfg: Config = toml::from_str(&applied).unwrap();
    assert!(validate_config(&root, &updated_cfg).is_empty());

    // Re-running recommend_config should yield no remaining recommendations
    let remaining = recommend_config(&root, &updated_cfg);
    assert!(
        remaining.is_empty(),
        "expected idempotent empty recs after apply, got: {:?}",
        remaining.iter().map(|r| &r.id).collect::<Vec<_>>()
    );

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn recommend_config_for_pure_swift_package() {
    let root = temp_dir("pure-spm");
    write(&root, "Package.swift", "// swift-tools-version: 5.9\n");
    write(
        &root,
        "Sources/Core/Math.swift",
        "public func add(_ a: Int, _ b: Int) -> Int { a + b }\n",
    );
    let cfg: Config = toml::from_str("[project]\nsources = [\"Sources\"]\n").unwrap();
    let recs = recommend_config(&root, &cfg);
    let ids: HashSet<&str> = recs.iter().map(|r| r.id.as_str()).collect();
    assert!(ids.contains("package/disable-ui-categories"));
    assert!(ids.contains("i18n/disable-unused"));
    assert!(ids.contains("spec/disable-unused"));
    assert!(ids.contains("project/enable-strict-mode"));
    assert!(!recs.iter().any(|r| r.id == "swift/elevate-any-view"));
    assert!(recs
        .iter()
        .any(|r| r.id == "package/disable-ui-categories" && r.impact == RecommendationImpact::Low));

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn clean_check_does_not_recommend_strict_when_zero_swift_files() {
    let root = temp_dir("empty-swift");
    let cfg = Config::default();
    let recs = recommend_config(&root, &cfg);
    assert!(!recs.iter().any(|r| r.id == "project/enable-strict-mode"));
    let _ = fs::remove_dir_all(&root);
}

#[cfg(feature = "cli")]
mod cli_binary_tests {
    use super::*;
    use serde_json::Value;
    use std::process::Command;
    use valint::config::CONFIG_FILE_NAME;

    fn valint_bin() -> Command {
        Command::new(env!("CARGO_BIN_EXE_valint"))
    }

    #[test]
    fn cli_config_subcommands_end_to_end() {
        let root = temp_dir("cli-config-e2e");
        write(
            &root,
            "App/Main.swift",
            "import SwiftUI\nstruct Main: View { var body: some View { EmptyView() } }\n",
        );
        write(&root, "Tests/MainTests.swift", "import Testing\n");
        write(
            &root,
            "App/Resources/Localizable.xcstrings",
            r#"{
  "sourceLanguage" : "en",
  "strings" : {
    "Hello" : {
      "localizations" : {
        "en" : { "stringUnit" : { "state" : "translated", "value" : "Hello" } },
        "pt" : { "stringUnit" : { "state" : "translated", "value" : "Olá" } }
      }
    }
  },
  "version" : "1.0"
}"#,
        );

        // Mutating without .valintconfig exits 1
        let missing = valint_bin()
            .args(["config", "--root"])
            .arg(&root)
            .args(["set", "project.strict", "true"])
            .output()
            .unwrap();
        assert_eq!(missing.status.code(), Some(1));

        // Init config
        let init_out = valint_bin()
            .args(["init", "--yes", "--root"])
            .arg(&root)
            .output()
            .unwrap();
        assert!(init_out.status.success());

        // show (cli, json, toml)
        let show_cli = valint_bin()
            .args(["config", "--root"])
            .arg(&root)
            .args(["show"])
            .output()
            .unwrap();
        assert!(show_cli.status.success());
        assert!(String::from_utf8_lossy(&show_cli.stdout).contains("Sources:"));

        let show_json = valint_bin()
            .args(["config", "--root"])
            .arg(&root)
            .args(["show", "--format", "json"])
            .output()
            .unwrap();
        assert!(show_json.status.success());
        let parsed: Value = serde_json::from_slice(&show_json.stdout).unwrap();
        assert!(parsed["config"].is_object());

        let show_toml = valint_bin()
            .args(["config", "--root"])
            .arg(&root)
            .args(["show", "--format", "toml"])
            .output()
            .unwrap();
        assert!(show_toml.status.success());
        assert!(String::from_utf8_lossy(&show_toml.stdout).contains("[project]"));

        // set / get / rule / disable / enable / unset
        let set_out = valint_bin()
            .args(["config", "--root"])
            .arg(&root)
            .args(["set", "swift.max_file_lines", "320"])
            .output()
            .unwrap();
        assert!(set_out.status.success());

        let get_out = valint_bin()
            .args(["config", "--root"])
            .arg(&root)
            .args(["get", "swift.max_file_lines"])
            .output()
            .unwrap();
        assert!(get_out.status.success());
        assert_eq!(String::from_utf8_lossy(&get_out.stdout).trim(), "320");

        let rule_out = valint_bin()
            .args(["config", "--root"])
            .arg(&root)
            .args(["rule", "swift/force-unwrap", "error"])
            .output()
            .unwrap();
        assert!(rule_out.status.success());

        let disable_out = valint_bin()
            .args(["config", "--root"])
            .arg(&root)
            .args(["disable", "numbers", "design"])
            .output()
            .unwrap();
        assert!(disable_out.status.success());

        let enable_out = valint_bin()
            .args(["config", "--root"])
            .arg(&root)
            .args(["enable", "design"])
            .output()
            .unwrap();
        assert!(enable_out.status.success());

        let rule_reset = valint_bin()
            .args(["config", "--root"])
            .arg(&root)
            .args(["rule", "swift/force-unwrap", "reset"])
            .output()
            .unwrap();
        assert!(rule_reset.status.success());

        // Invalid key/value exits 2
        let bad_key = valint_bin()
            .args(["config", "--root"])
            .arg(&root)
            .args(["set", "bogus.key", "1"])
            .output()
            .unwrap();
        assert_eq!(bad_key.status.code(), Some(2));

        let bad_rule = valint_bin()
            .args(["config", "--root"])
            .arg(&root)
            .args(["rule", "swift/nope", "error"])
            .output()
            .unwrap();
        assert_eq!(bad_rule.status.code(), Some(2));

        // recommend & recommend --json & recommend --apply --yes
        let rec_json = valint_bin()
            .args(["config", "--root"])
            .arg(&root)
            .args(["recommend", "--format", "json"])
            .output()
            .unwrap();
        assert!(rec_json.status.success());
        let recs: Value = serde_json::from_slice(&rec_json.stdout).unwrap();
        assert!(recs.as_array().is_some_and(|a| !a.is_empty()));

        let apply_out = valint_bin()
            .args(["config", "--root"])
            .arg(&root)
            .args(["recommend", "--apply", "--yes"])
            .output()
            .unwrap();
        assert!(
            apply_out.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&apply_out.stderr)
        );

        let rec_after = valint_bin()
            .args(["config", "--root"])
            .arg(&root)
            .args(["recommend", "--format", "json"])
            .output()
            .unwrap();
        assert!(rec_after.status.success());
        let recs_after: Value = serde_json::from_slice(&rec_after.stdout).unwrap();
        assert_eq!(recs_after.as_array().map(Vec::len), Some(0));

        // Doctor still passes on resulting config
        let doc_out = valint_bin()
            .args(["doctor", "--root"])
            .arg(&root)
            .output()
            .unwrap();
        assert!(
            doc_out.status.success(),
            "doctor failed for {}: {}",
            root.join(CONFIG_FILE_NAME).display(),
            String::from_utf8_lossy(&doc_out.stdout)
        );

        // Non-TTY `valint config` prints summary cleanly
        let bare_out = valint_bin()
            .args(["config", "--root"])
            .arg(&root)
            .output()
            .unwrap();
        assert!(bare_out.status.success());
        assert!(String::from_utf8_lossy(&bare_out.stdout).contains("Strict:"));

        let _ = fs::remove_dir_all(&root);
    }
}
