use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use valint::config::{
    detect_project, generate_starter_config, render_config, validate_config, Config, InitOptions,
    InitPreset,
};
use valint::diagnostic::{Category, Severity};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(name: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "valint-cli-init-{}-{}-{}",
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

fn create_sample_app_fixture(root: &Path) {
    write_file(root, "App/Main.swift", "import SwiftUI\n");
    write_file(root, "Shared/Model.swift", "struct Model {}\n");
    write_file(root, "Tests/AppTests.swift", "import Testing\n");
    write_file(
        root,
        "Packages/Core/Sources/Core.swift",
        "public enum Core {}\n",
    );
    write_file(
        root,
        "Packages/Core/Tests/CoreTests.swift",
        "import Testing\n",
    );
    write_file(root, "Package.swift", "// swift-tools-version: 5.9\n");
    write_file(root, "project.yml", "name: SampleApp\n");
    write_file(
        root,
        "SampleApp.xcodeproj/project.pbxproj",
        "// !$*UTF8*$!\n",
    );
    write_file(
        root,
        "App/Resources/Localizable.xcstrings",
        r#"{
  "sourceLanguage": "en",
  "strings": {
    "Hello": {
      "localizations": {
        "en": { "stringUnit": { "state": "translated", "value": "Hello" } },
        "pt": { "stringUnit": { "state": "translated", "value": "Olá" } }
      }
    }
  },
  "version": "1.0"
}"#,
    );
    // Excluded directories with decoy catalogs that must be ignored
    write_file(
        root,
        ".build/Ignored/Decoy.xcstrings",
        r#"{"sourceLanguage":"fr","strings":{}}"#,
    );
    write_file(
        root,
        "DerivedData/Ignored/Decoy.xcstrings",
        r#"{"sourceLanguage":"de","strings":{}}"#,
    );
    write_file(
        root,
        "Pods/Ignored/Decoy.xcstrings",
        r#"{"sourceLanguage":"es","strings":{}}"#,
    );
}

#[test]
fn detect_project_discovers_app_spm_catalogs_and_ignores_excludes() {
    let root = temp_dir("detect");
    create_sample_app_fixture(&root);

    let detection = detect_project(&root);
    assert_eq!(
        detection.sources,
        vec!["App", "Shared", "Packages/Core/Sources"]
    );
    assert_eq!(detection.tests, vec!["Tests", "Packages/Core/Tests"]);
    assert_eq!(
        detection.catalogs,
        vec!["App/Resources/Localizable.xcstrings"]
    );
    assert_eq!(detection.detected_languages, vec!["en", "pt"]);
    assert_eq!(detection.spec_file.as_deref(), Some("project.yml"));
    assert_eq!(
        detection.pbxproj_file.as_deref(),
        Some("SampleApp.xcodeproj/project.pbxproj")
    );
    assert!(detection.has_package_swift);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn detect_project_defaults_for_empty_directory() {
    let root = temp_dir("empty");
    let detection = detect_project(&root);

    assert_eq!(detection.sources, vec!["."]);
    assert!(detection.tests.is_empty());
    assert!(detection.catalogs.is_empty());
    assert_eq!(detection.detected_languages, vec!["en"]);
    assert_eq!(detection.spec_file, None);
    assert_eq!(detection.pbxproj_file, None);
    assert!(!detection.has_package_swift);

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn preset_parse_and_as_str_roundtrip() {
    for preset in InitPreset::ALL {
        assert_eq!(InitPreset::parse(preset.as_str()), Some(*preset));
    }
    assert_eq!(InitPreset::parse("STRICT"), Some(InitPreset::Strict));
    assert_eq!(InitPreset::parse("spm"), Some(InitPreset::Package));
    assert_eq!(InitPreset::parse("unknown"), None);
}

#[test]
fn render_config_all_presets_parse_and_validate_cleanly() {
    let root = temp_dir("presets-with-catalogs");
    create_sample_app_fixture(&root);
    let detection = detect_project(&root);

    for preset in InitPreset::ALL {
        let opts = InitOptions::from_detection(&detection, *preset);
        let toml_text = render_config(&opts);
        let cfg: Config = toml::from_str(&toml_text)
            .unwrap_or_else(|e| panic!("preset {} produced invalid TOML: {}", preset.as_str(), e));
        let issues = validate_config(&root, &cfg);
        assert!(
            issues.is_empty(),
            "preset {} produced doctor issues: {:?}",
            preset.as_str(),
            issues
        );
        assert_eq!(cfg.i18n.languages, vec!["en", "pt"]);
        assert_eq!(cfg.i18n.catalogs.len(), 1);

        match preset {
            InitPreset::Standard => {
                assert!(!cfg.project.strict);
                for cat in Category::ALL {
                    assert!(cfg.is_category_enabled(*cat));
                }
            }
            InitPreset::Strict => {
                assert!(cfg.project.strict);
                assert_eq!(
                    cfg.rules.get("swift/any-view").copied(),
                    Some(Severity::Error)
                );
                assert_eq!(
                    cfg.rules.get("swift/force-unwrap").copied(),
                    Some(Severity::Error)
                );
                assert_eq!(
                    cfg.rules.get("numbers/magic-number").copied(),
                    Some(Severity::Warning)
                );
                for cat in Category::ALL {
                    assert!(cfg.is_category_enabled(*cat));
                }
            }
            InitPreset::Package => {
                assert!(cfg.is_category_enabled(Category::Swift));
                assert!(cfg.is_category_enabled(Category::Logs));
                assert!(cfg.is_category_enabled(Category::Numbers));
                assert!(cfg.is_category_enabled(Category::Tests));
                assert!(cfg.is_category_enabled(Category::Strings));
                assert!(cfg.is_category_enabled(Category::I18n)); // catalog present
                assert!(!cfg.is_category_enabled(Category::Design));
                assert!(!cfg.is_category_enabled(Category::A11y));
                assert!(!cfg.is_category_enabled(Category::Spec));
            }
            InitPreset::Minimal => {
                assert!(cfg.is_category_enabled(Category::Swift));
                assert!(cfg.is_category_enabled(Category::Logs));
                assert!(cfg.is_category_enabled(Category::Tests));
                assert!(cfg.is_category_enabled(Category::I18n)); // catalog present
                assert!(!cfg.is_category_enabled(Category::Design));
                assert!(!cfg.is_category_enabled(Category::Numbers));
                assert!(!cfg.is_category_enabled(Category::Strings));
                assert!(!cfg.is_category_enabled(Category::A11y));
                assert!(!cfg.is_category_enabled(Category::Spec));
            }
        }
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn package_and_minimal_disable_i18n_without_catalogs() {
    let root = temp_dir("no-catalogs");
    write_file(&root, "Sources/Lib.swift", "public struct Lib {}\n");
    write_file(&root, "Tests/LibTests.swift", "import Testing\n");
    write_file(&root, "Package.swift", "// swift-tools-version: 5.9\n");

    let detection = detect_project(&root);
    assert_eq!(detection.recommended_preset(), InitPreset::Package);

    for preset in [InitPreset::Package, InitPreset::Minimal] {
        let opts = InitOptions::from_detection(&detection, preset);
        let cfg: Config = toml::from_str(&render_config(&opts)).unwrap();
        assert!(!cfg.is_category_enabled(Category::I18n));
        assert!(validate_config(&root, &cfg).is_empty());
    }

    let _ = fs::remove_dir_all(&root);
}

#[test]
fn generate_starter_config_remains_valid_toml() {
    let root = temp_dir("starter");
    create_sample_app_fixture(&root);

    let text = generate_starter_config(&root);
    let cfg: Config = toml::from_str(&text).unwrap();
    assert!(!cfg.project.strict);
    assert!(validate_config(&root, &cfg).is_empty());

    let _ = fs::remove_dir_all(&root);
}

#[cfg(feature = "cli")]
mod cli_binary_tests {
    use super::*;
    use serde_json::Value;
    use std::process::Command;
    use valint::config::CONFIG_FILE_NAME;

    fn valint_cmd() -> Command {
        Command::new(env!("CARGO_BIN_EXE_valint"))
    }

    #[test]
    fn cli_init_yes_presets_overwrite_and_doctor() {
        let root = temp_dir("cli-bin");
        create_sample_app_fixture(&root);
        let cfg_path = root.join(CONFIG_FILE_NAME);

        // 1. init --yes (defaults to Standard)
        let out = valint_cmd()
            .args(["init", "--yes", "--root"])
            .arg(&root)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "stderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8_lossy(&out.stdout);
        assert!(stdout.contains("created"));
        assert!(stdout.contains("preset:     standard"));
        assert!(cfg_path.is_file());

        let std_cfg: Config = toml::from_str(&fs::read_to_string(&cfg_path).unwrap()).unwrap();
        assert!(!std_cfg.project.strict);
        assert_eq!(std_cfg.i18n.languages, vec!["en", "pt"]);

        // 2. doctor passes on generated config
        let doc = valint_cmd()
            .args(["doctor", "--root"])
            .arg(&root)
            .output()
            .unwrap();
        assert!(
            doc.status.success(),
            "doctor stderr: {}",
            String::from_utf8_lossy(&doc.stderr)
        );
        assert!(String::from_utf8_lossy(&doc.stdout).contains("doctor: ok"));

        // 3. overwrite protection without --force
        let original = fs::read_to_string(&cfg_path).unwrap();
        let refused = valint_cmd()
            .args(["init", "--yes", "--preset", "strict", "--root"])
            .arg(&root)
            .output()
            .unwrap();
        assert_eq!(refused.status.code(), Some(1));
        assert_eq!(fs::read_to_string(&cfg_path).unwrap(), original);

        // 4. overwrite with --force for strict, package, minimal
        for (preset, expected_strict, expected_design) in [
            ("strict", true, true),
            ("package", false, false),
            ("minimal", false, false),
        ] {
            let out = valint_cmd()
                .args(["init", "--yes", "--force", "--preset", preset, "--root"])
                .arg(&root)
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "preset {} failed: {}",
                preset,
                String::from_utf8_lossy(&out.stderr)
            );
            let cfg: Config = toml::from_str(&fs::read_to_string(&cfg_path).unwrap()).unwrap();
            assert_eq!(cfg.project.strict, expected_strict);
            assert_eq!(cfg.is_category_enabled(Category::Design), expected_design);

            let doc = valint_cmd()
                .args(["doctor", "--root"])
                .arg(&root)
                .output()
                .unwrap();
            assert!(doc.status.success(), "doctor failed for preset {}", preset);
        }

        // 5. invalid preset exits with code 2
        let bad = valint_cmd()
            .args(["init", "--yes", "--force", "--preset", "bogus", "--root"])
            .arg(&root)
            .output()
            .unwrap();
        assert_eq!(bad.status.code(), Some(2));

        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn cli_rules_json_and_grouped_text() {
        let json_out = valint_cmd()
            .args(["rules", "--format", "json"])
            .output()
            .unwrap();
        assert!(json_out.status.success());
        let parsed: Value = serde_json::from_slice(&json_out.stdout).unwrap();
        assert!(parsed.is_array());
        assert!(parsed.as_array().unwrap().len() >= 50);

        let text_out = valint_cmd().args(["rules"]).output().unwrap();
        assert!(text_out.status.success());
        let text = String::from_utf8_lossy(&text_out.stdout);
        assert!(text.contains("design ("));
        assert!(text.contains("swift ("));
        assert!(text.contains("across"));
        assert!(text.contains("categories"));
    }
}
