use crate::diagnostic::{rule_default_severity, Category, Severity};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub const CONFIG_FILE_NAME: &str = ".valintconfig";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub project: ProjectConfig,
    pub rules: BTreeMap<String, Severity>,
    pub design: DesignConfig,
    pub i18n: I18nConfig,
    pub strings: StringsConfig,
    pub logs: LogsConfig,
    pub swift: SwiftConfig,
    pub numbers: NumbersConfig,
    pub tests: TestsConfig,
    pub a11y: A11yConfig,
    pub spec: SpecConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ProjectConfig {
    pub sources: Vec<String>,
    pub tests: Vec<String>,
    pub exclude: Vec<String>,
    pub ignore_aliases: Vec<String>,
    pub forbidden_ignores: Vec<String>,
    pub strict: bool,
}

impl Default for ProjectConfig {
    fn default() -> Self {
        Self {
            sources: vec![".".to_string()],
            tests: Vec::new(),
            exclude: vec![
                "**/.build/**".to_string(),
                "**/.git/**".to_string(),
                "**/DerivedData/**".to_string(),
                "**/Pods/**".to_string(),
                "**/Carthage/**".to_string(),
                "**/SourcePackages/**".to_string(),
                "**/target/**".to_string(),
                "**/node_modules/**".to_string(),
            ],
            ignore_aliases: Vec::new(),
            forbidden_ignores: Vec::new(),
            strict: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct DesignConfig {
    pub enabled: bool,
    pub paths: Vec<String>,
    pub token_paths: Vec<String>,
    pub tint_only_paths: Vec<String>,
    pub allowed_spacing: Vec<String>,
    pub allowed_padding: Vec<String>,
    pub allowed_radius: Vec<String>,
    pub tint_band: Option<[f64; 2]>,
    pub tint_token_hint: String,
    pub spacing_token_hint: String,
    pub radius_token_hint: String,
    pub system_colors_paths: Vec<String>,
    pub system_color_hint: String,
    pub prominent_requires_tint: bool,
    pub prominent_tint_hint: String,
    pub prominent_window: usize,
    pub forbid_raw_hex_colors: bool,
}

impl Default for DesignConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            paths: Vec::new(),
            token_paths: Vec::new(),
            tint_only_paths: Vec::new(),
            allowed_spacing: vec!["0".to_string()],
            allowed_padding: vec!["0".to_string()],
            allowed_radius: Vec::new(),
            tint_band: None,
            tint_token_hint: "a tint token".to_string(),
            spacing_token_hint: "a Spacing token".to_string(),
            radius_token_hint: "a Radius token".to_string(),
            system_colors_paths: Vec::new(),
            system_color_hint: "a brand ink token".to_string(),
            prominent_requires_tint: false,
            prominent_tint_hint: "a brand accent token".to_string(),
            prominent_window: 3,
            forbid_raw_hex_colors: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct CatalogConfig {
    pub path: String,
    pub check_stale: bool,
    pub check_orphans: bool,
}

impl Default for CatalogConfig {
    fn default() -> Self {
        Self {
            path: String::new(),
            check_stale: true,
            check_orphans: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct I18nConfig {
    pub enabled: bool,
    pub catalogs: Vec<CatalogConfig>,
    pub languages: Vec<String>,
    pub forbid_accents_in: Vec<String>,
    pub allowlist: Vec<String>,
    pub check_placeholder_parity: bool,
}

impl Default for I18nConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            catalogs: Vec::new(),
            languages: vec!["en".to_string()],
            forbid_accents_in: vec!["en".to_string()],
            allowlist: Vec::new(),
            check_placeholder_parity: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct StringsConfig {
    pub enabled: bool,
    pub ui_paths: Vec<String>,
    pub comment_paths: Vec<String>,
    pub skip_ui_files: Vec<String>,
    pub extra_ui_calls: Vec<String>,
    pub non_ui_line_patterns: Vec<String>,
    pub comment_language: Option<String>,
    pub max_comment_lines: Option<usize>,
}

impl Default for StringsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            ui_paths: Vec::new(),
            comment_paths: Vec::new(),
            skip_ui_files: Vec::new(),
            extra_ui_calls: Vec::new(),
            non_ui_line_patterns: Vec::new(),
            comment_language: None,
            max_comment_lines: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct LogsConfig {
    pub enabled: bool,
    pub paths: Vec<String>,
    pub forbid_raw_print: bool,
    pub logger_patterns: Vec<String>,
    pub log_language: Option<String>,
    pub require_privacy_for_sensitive: bool,
    pub sensitive_identifiers: Vec<String>,
    pub forbid_empty_log: bool,
}

impl Default for LogsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            paths: Vec::new(),
            forbid_raw_print: true,
            logger_patterns: vec![
                r"Logger\(".to_string(),
                r"\bos_log\b".to_string(),
                r"\bprint\(".to_string(),
                r"\bdebugPrint\(".to_string(),
                r"\bNSLog\(".to_string(),
                r"\bassert\(".to_string(),
                r"\bassertionFailure\(".to_string(),
                r"\bprecondition\(".to_string(),
                r"\bfatalError\(".to_string(),
            ],
            log_language: None,
            require_privacy_for_sensitive: true,
            sensitive_identifiers: vec![
                "password".to_string(),
                "passphrase".to_string(),
                "secret".to_string(),
                "token".to_string(),
                "apikey".to_string(),
                "api_key".to_string(),
                "privatekey".to_string(),
                "private_key".to_string(),
                "iban".to_string(),
                "pin".to_string(),
                "cardnumber".to_string(),
                "card_number".to_string(),
                "cvv".to_string(),
            ],
            forbid_empty_log: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SwiftConfig {
    pub enabled: bool,
    pub paths: Vec<String>,
    pub max_file_lines: usize,
    pub max_function_lines: usize,
    pub max_type_lines: usize,
    pub max_params: usize,
}

impl Default for SwiftConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            paths: Vec::new(),
            max_file_lines: 400,
            max_function_lines: 50,
            max_type_lines: 250,
            max_params: 8,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NumbersConfig {
    pub enabled: bool,
    pub paths: Vec<String>,
    pub exclude_paths: Vec<String>,
    pub allowed: Vec<String>,
    pub ignore_constants: bool,
    pub ignore_enum_cases: bool,
    pub ignore_array_subscripts: bool,
    pub ignore_design_calls: bool,
}

impl Default for NumbersConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            paths: Vec::new(),
            exclude_paths: Vec::new(),
            allowed: vec![
                "0".to_string(),
                "1".to_string(),
                "-1".to_string(),
                "2".to_string(),
                "0.0".to_string(),
                "0.5".to_string(),
                "1.0".to_string(),
                "100".to_string(),
                "1000".to_string(),
            ],
            ignore_constants: true,
            ignore_enum_cases: true,
            ignore_array_subscripts: true,
            ignore_design_calls: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct TestsConfig {
    pub enabled: bool,
    pub paths: Vec<String>,
    pub assertion_patterns: Vec<String>,
}

impl Default for TestsConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            paths: Vec::new(),
            assertion_patterns: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct SensitiveFormatterRule {
    pub pattern: String,
    pub guards: Vec<String>,
    pub message: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct ViewDependencyRule {
    pub paths: Vec<String>,
    pub trigger: String,
    pub required: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct A11yConfig {
    pub enabled: bool,
    pub paths: Vec<String>,
    pub kit_paths: Vec<String>,
    pub chart_marks: Vec<String>,
    pub sensitive_formatters: Vec<SensitiveFormatterRule>,
    pub view_dependencies: Vec<ViewDependencyRule>,
}

impl Default for A11yConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            paths: Vec::new(),
            kit_paths: Vec::new(),
            chart_marks: vec![
                "SectorMark(".to_string(),
                "BarMark(".to_string(),
                "LineMark(".to_string(),
                "AreaMark(".to_string(),
                "PointMark(".to_string(),
            ],
            sensitive_formatters: Vec::new(),
            view_dependencies: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct RequiredResource {
    pub target: String,
    pub path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SpecConfig {
    pub enabled: bool,
    pub spec_file: Option<String>,
    pub pbxproj_file: Option<String>,
    pub parse_consumed_keys: Vec<String>,
    pub required_target_resources: Vec<RequiredResource>,
    pub allowed_resource_suffixes: Vec<String>,
}

impl Default for SpecConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            spec_file: None,
            pbxproj_file: None,
            parse_consumed_keys: vec![
                "productName".to_string(),
                "templates".to_string(),
                "templateAttributes".to_string(),
            ],
            required_target_resources: Vec::new(),
            allowed_resource_suffixes: vec![
                ".xcassets".to_string(),
                ".xcstrings".to_string(),
                ".strings".to_string(),
                ".stringsdict".to_string(),
                ".png".to_string(),
                ".pdf".to_string(),
                ".ttf".to_string(),
                ".otf".to_string(),
            ],
        }
    }
}

impl Config {
    pub fn discover(
        root: &Path,
        explicit: Option<&Path>,
    ) -> Result<(Self, Option<PathBuf>, PathBuf), String> {
        if let Some(cfg_path) = explicit {
            let text = fs::read_to_string(cfg_path)
                .map_err(|e| format!("failed to read config {}: {}", cfg_path.display(), e))?;
            let cfg: Config = toml::from_str(&text)
                .map_err(|e| format!("invalid TOML in {}: {}", cfg_path.display(), e))?;
            let resolved_root = if root == Path::new(".") {
                cfg_path
                    .parent()
                    .filter(|p| !p.as_os_str().is_empty())
                    .map(PathBuf::from)
                    .unwrap_or_else(|| PathBuf::from("."))
            } else {
                root.to_path_buf()
            };
            return Ok((cfg, Some(cfg_path.to_path_buf()), resolved_root));
        }

        let canonical_root = root.canonicalize().unwrap_or_else(|_| root.to_path_buf());
        let mut dir = canonical_root.as_path();
        loop {
            let candidate = dir.join(CONFIG_FILE_NAME);
            if candidate.is_file() {
                let text = fs::read_to_string(&candidate)
                    .map_err(|e| format!("failed to read config {}: {}", candidate.display(), e))?;
                let cfg: Config = toml::from_str(&text)
                    .map_err(|e| format!("invalid TOML in {}: {}", candidate.display(), e))?;
                return Ok((cfg, Some(candidate), dir.to_path_buf()));
            }
            match dir.parent() {
                Some(parent) => dir = parent,
                None => break,
            }
        }

        Ok((Config::default(), None, canonical_root))
    }

    pub fn severity_for(&self, rule_id: &str, category: Category) -> Severity {
        if let Some(&sev) = self.rules.get(rule_id) {
            return sev;
        }
        if let Some(&sev) = self.rules.get(category.as_str()) {
            return sev;
        }
        rule_default_severity(rule_id)
    }

    pub fn severity_with_default(
        &self,
        rule_id: &str,
        category: Category,
        default: Severity,
    ) -> Severity {
        if let Some(&sev) = self.rules.get(rule_id) {
            return sev;
        }
        if let Some(&sev) = self.rules.get(category.as_str()) {
            return sev;
        }
        default
    }

    pub fn is_category_enabled(&self, category: Category) -> bool {
        if matches!(self.rules.get(category.as_str()), Some(Severity::Off)) {
            return false;
        }
        match category {
            Category::Design => self.design.enabled,
            Category::I18n => self.i18n.enabled,
            Category::Strings => self.strings.enabled,
            Category::Logs => self.logs.enabled,
            Category::Swift => self.swift.enabled,
            Category::Numbers => self.numbers.enabled,
            Category::Tests => self.tests.enabled,
            Category::A11y => self.a11y.enabled,
            Category::Spec => self.spec.enabled,
        }
    }

    pub fn effective_design_paths(&self) -> &[String] {
        if self.design.paths.is_empty() {
            &self.project.sources
        } else {
            &self.design.paths
        }
    }

    pub fn effective_ui_paths(&self) -> &[String] {
        if self.strings.ui_paths.is_empty() {
            &self.project.sources
        } else {
            &self.strings.ui_paths
        }
    }

    pub fn effective_comment_paths(&self) -> &[String] {
        if self.strings.comment_paths.is_empty() {
            &self.project.sources
        } else {
            &self.strings.comment_paths
        }
    }

    pub fn effective_logs_paths(&self) -> &[String] {
        if self.logs.paths.is_empty() {
            &self.project.sources
        } else {
            &self.logs.paths
        }
    }

    pub fn effective_swift_paths(&self) -> &[String] {
        if self.swift.paths.is_empty() {
            &self.project.sources
        } else {
            &self.swift.paths
        }
    }

    pub fn effective_numbers_paths(&self) -> &[String] {
        if self.numbers.paths.is_empty() {
            &self.project.sources
        } else {
            &self.numbers.paths
        }
    }

    pub fn effective_tests_paths(&self) -> &[String] {
        if self.tests.paths.is_empty() {
            &self.project.tests
        } else {
            &self.tests.paths
        }
    }

    pub fn effective_a11y_paths(&self) -> &[String] {
        if self.a11y.paths.is_empty() {
            &self.project.sources
        } else {
            &self.a11y.paths
        }
    }
}

const EXCLUDED_SCAN_DIRS: &[&str] = &[
    ".build",
    ".git",
    "DerivedData",
    "Pods",
    "Carthage",
    "SourcePackages",
    "target",
    "node_modules",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectDetection {
    pub sources: Vec<String>,
    pub tests: Vec<String>,
    pub catalogs: Vec<String>,
    pub detected_languages: Vec<String>,
    pub spec_file: Option<String>,
    pub pbxproj_file: Option<String>,
    pub has_package_swift: bool,
}

impl ProjectDetection {
    pub fn recommended_preset(&self) -> InitPreset {
        if self.has_package_swift && self.spec_file.is_none() && self.pbxproj_file.is_none() {
            InitPreset::Package
        } else {
            InitPreset::Standard
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InitPreset {
    Standard,
    Strict,
    Package,
    Minimal,
}

impl InitPreset {
    pub const ALL: &'static [InitPreset] = &[
        InitPreset::Standard,
        InitPreset::Strict,
        InitPreset::Package,
        InitPreset::Minimal,
    ];

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "standard" | "default" => Some(InitPreset::Standard),
            "strict" => Some(InitPreset::Strict),
            "package" | "spm" | "swift-package" => Some(InitPreset::Package),
            "minimal" | "min" => Some(InitPreset::Minimal),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            InitPreset::Standard => "standard",
            InitPreset::Strict => "strict",
            InitPreset::Package => "package",
            InitPreset::Minimal => "minimal",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            InitPreset::Standard => "Standard",
            InitPreset::Strict => "Strict",
            InitPreset::Package => "Swift Package",
            InitPreset::Minimal => "Minimal",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            InitPreset::Standard => "Balanced defaults with all categories enabled",
            InitPreset::Strict => {
                "Strict mode (warnings as errors) with elevated Swift & numbers rules"
            }
            InitPreset::Package => {
                "Tailored for SwiftPM libraries (swift, logs, numbers, tests, strings)"
            }
            InitPreset::Minimal => "Gradual adoption (swift, logs, tests; i18n if catalogs exist)",
        }
    }

    pub fn default_categories(self, detection: &ProjectDetection) -> Vec<Category> {
        let has_catalogs = !detection.catalogs.is_empty();
        match self {
            InitPreset::Standard | InitPreset::Strict => Category::ALL.to_vec(),
            InitPreset::Package => {
                let mut cats = vec![
                    Category::Swift,
                    Category::Logs,
                    Category::Numbers,
                    Category::Tests,
                    Category::Strings,
                ];
                if has_catalogs {
                    cats.push(Category::I18n);
                }
                cats
            }
            InitPreset::Minimal => {
                let mut cats = vec![Category::Swift, Category::Logs, Category::Tests];
                if has_catalogs {
                    cats.push(Category::I18n);
                }
                cats
            }
        }
    }
}

#[derive(Debug, Clone)]
pub struct InitOptions {
    pub sources: Vec<String>,
    pub tests: Vec<String>,
    pub catalogs: Vec<String>,
    pub languages: Vec<String>,
    pub enabled_categories: Vec<Category>,
    pub strict: bool,
    pub spec_file: Option<String>,
    pub pbxproj_file: Option<String>,
    pub preset: InitPreset,
    pub comment_language: Option<String>,
    pub log_language: Option<String>,
}

impl InitOptions {
    pub fn from_detection(detection: &ProjectDetection, preset: InitPreset) -> Self {
        let languages = if detection.detected_languages.is_empty() {
            vec!["en".to_string()]
        } else {
            detection.detected_languages.clone()
        };
        Self {
            sources: detection.sources.clone(),
            tests: detection.tests.clone(),
            catalogs: detection.catalogs.clone(),
            languages,
            enabled_categories: preset.default_categories(detection),
            strict: matches!(preset, InitPreset::Strict),
            spec_file: detection.spec_file.clone(),
            pbxproj_file: detection.pbxproj_file.clone(),
            preset,
            comment_language: None,
            log_language: None,
        }
    }

    pub fn is_enabled(&self, cat: Category) -> bool {
        self.enabled_categories.contains(&cat)
    }
}

fn is_excluded_dir(name: &str) -> bool {
    EXCLUDED_SCAN_DIRS.contains(&name)
}

fn sorted_subdirs(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|name| !is_excluded_dir(name))
        .collect();
    names.sort();
    names
}

fn parse_catalog_languages(path: &Path, langs: &mut BTreeSet<String>) {
    let Ok(text) = fs::read_to_string(path) else {
        return;
    };
    let Ok(json) = serde_json::from_str::<Value>(&text) else {
        return;
    };
    if let Some(src_lang) = json.get("sourceLanguage").and_then(Value::as_str) {
        if !src_lang.trim().is_empty() {
            langs.insert(src_lang.trim().to_string());
        }
    }
    if let Some(strings) = json.get("strings").and_then(Value::as_object) {
        for entry in strings.values() {
            if let Some(locs) = entry.get("localizations").and_then(Value::as_object) {
                for lang in locs.keys() {
                    if !lang.trim().is_empty() {
                        langs.insert(lang.trim().to_string());
                    }
                }
            }
        }
    }
}

pub fn detect_project(root: &Path) -> ProjectDetection {
    let mut sources = Vec::new();
    for candidate in ["App", "Sources", "Widget", "Shared"] {
        if root.join(candidate).is_dir() {
            sources.push(candidate.to_string());
        }
    }

    let mut tests = Vec::new();
    for candidate in ["Tests", "UITests"] {
        if root.join(candidate).is_dir() {
            tests.push(candidate.to_string());
        }
    }

    let packages_dir = root.join("Packages");
    if packages_dir.is_dir() {
        for pkg in sorted_subdirs(&packages_dir) {
            let pkg_src = format!("Packages/{}/Sources", pkg);
            if root.join(&pkg_src).is_dir() {
                sources.push(pkg_src);
            }
            let pkg_tests = format!("Packages/{}/Tests", pkg);
            if root.join(&pkg_tests).is_dir() {
                tests.push(pkg_tests);
            }
        }
    }

    if sources.is_empty() {
        sources.push(".".to_string());
    }

    let mut catalogs = Vec::new();
    for entry in walkdir::WalkDir::new(root)
        .max_depth(5)
        .into_iter()
        .filter_entry(|e| {
            if e.depth() == 0 {
                return true;
            }
            if e.file_type().is_dir() {
                if let Some(name) = e.file_name().to_str() {
                    return !is_excluded_dir(name);
                }
            }
            true
        })
        .filter_map(Result::ok)
    {
        if entry.file_type().is_file()
            && entry
                .path()
                .extension()
                .is_some_and(|ext| ext == "xcstrings")
        {
            if let Ok(rel) = entry.path().strip_prefix(root) {
                catalogs.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    catalogs.sort();

    let mut lang_set = BTreeSet::new();
    for cat in &catalogs {
        parse_catalog_languages(&root.join(cat), &mut lang_set);
    }
    let detected_languages = if lang_set.is_empty() {
        vec!["en".to_string()]
    } else {
        lang_set.into_iter().collect()
    };

    let spec_file = if root.join("project.yml").is_file() {
        Some("project.yml".to_string())
    } else {
        None
    };

    let pbxproj_file = sorted_subdirs(root).into_iter().find_map(|name| {
        if name.ends_with(".xcodeproj") {
            let rel = format!("{}/project.pbxproj", name);
            if root.join(&rel).is_file() {
                return Some(rel);
            }
        }
        None
    });

    let has_package_swift = root.join("Package.swift").is_file();

    ProjectDetection {
        sources,
        tests,
        catalogs,
        detected_languages,
        spec_file,
        pbxproj_file,
        has_package_swift,
    }
}

fn toml_quote(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

fn toml_string_array(items: &[String]) -> String {
    items
        .iter()
        .map(|s| toml_quote(s))
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn render_config(opts: &InitOptions) -> String {
    let sources = if opts.sources.is_empty() {
        toml_quote(".")
    } else {
        toml_string_array(&opts.sources)
    };
    let tests = toml_string_array(&opts.tests);

    let languages = if opts.languages.is_empty() {
        vec!["en".to_string()]
    } else {
        opts.languages.clone()
    };
    let languages_str = toml_string_array(&languages);
    let forbid_accents: Vec<String> = languages
        .iter()
        .filter(|l| l.eq_ignore_ascii_case("en"))
        .cloned()
        .collect();
    let forbid_accents_str = toml_string_array(&forbid_accents);

    let rules_block = match opts.preset {
        InitPreset::Strict => {
            r#"# Strict preset rule overrides ("error" | "warn" | "info" | "off")
"numbers/magic-number" = "warn"
"swift/any-view" = "error"
"swift/force-unwrap" = "error""#
        }
        _ => {
            r#"# Override any rule or entire category: "error" | "warn" | "info" | "off"
# "swift/any-view" = "warn"
# "numbers/magic-number" = "warn"
# "design/raw-color-literal" = "warn""#
        }
    };

    let catalog_block = if opts.catalogs.is_empty() {
        "# [[i18n.catalogs]]\n# path = \"App/Resources/Localizable.xcstrings\"\n# check_stale = true".to_string()
    } else {
        opts.catalogs
            .iter()
            .map(|c| {
                let stale = c.contains("Localizable");
                format!(
                    "[[i18n.catalogs]]\npath = {}\ncheck_stale = {}",
                    toml_quote(c),
                    stale
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    };

    let comment_lang_line = match opts.comment_language {
        Some(ref lang) => format!("comment_language = {}", toml_quote(lang)),
        None => "# comment_language = \"en\"".to_string(),
    };

    let log_lang_line = match opts.log_language {
        Some(ref lang) => format!("log_language = {}", toml_quote(lang)),
        None => "# log_language = \"en\"".to_string(),
    };

    let spec_file_line = match opts.spec_file {
        Some(ref spec) => format!("spec_file = {}", toml_quote(spec)),
        None => "# spec_file = \"project.yml\"".to_string(),
    };

    let pbxproj_line = match opts.pbxproj_file {
        Some(ref pbx) => format!("pbxproj_file = {}", toml_quote(pbx)),
        None => "# pbxproj_file = \"App.xcodeproj/project.pbxproj\"".to_string(),
    };

    format!(
        r#"# valint configuration (preset: {preset}) — https://github.com/ruivalente99/valint

[project]
sources = [{sources}]
tests = [{tests}]
exclude = ["**/.build/**", "**/.git/**", "**/DerivedData/**", "**/Pods/**", "**/Carthage/**"]
# ignore_aliases = ["design-ignore"]
# forbidden_ignores = ["i18n-ignore"]
strict = {strict}

[rules]
{rules_block}

[design]
enabled = {design}
allowed_spacing = ["0"]
allowed_padding = ["0"]
# tint_band = [0.14, 0.19]
# prominent_requires_tint = true

[i18n]
enabled = {i18n}
languages = [{languages_str}]
forbid_accents_in = [{forbid_accents_str}]
check_placeholder_parity = true

{catalog_block}

[strings]
enabled = {strings}
{comment_lang_line}
# max_comment_lines = 4

[logs]
enabled = {logs}
forbid_raw_print = true
{log_lang_line}
require_privacy_for_sensitive = true
forbid_empty_log = true

[swift]
enabled = {swift}
max_file_lines = 400
max_function_lines = 50
max_type_lines = 250
max_params = 8

[numbers]
enabled = {numbers}
allowed = ["0", "1", "-1", "2", "0.0", "0.5", "1.0", "100", "1000"]
ignore_constants = true
ignore_enum_cases = true
ignore_array_subscripts = true
ignore_design_calls = true

[tests]
enabled = {tests_enabled}

[a11y]
enabled = {a11y}

[spec]
enabled = {spec}
{spec_file_line}
{pbxproj_line}
"#,
        preset = opts.preset.as_str(),
        strict = opts.strict,
        design = opts.is_enabled(Category::Design),
        i18n = opts.is_enabled(Category::I18n),
        strings = opts.is_enabled(Category::Strings),
        logs = opts.is_enabled(Category::Logs),
        swift = opts.is_enabled(Category::Swift),
        numbers = opts.is_enabled(Category::Numbers),
        tests_enabled = opts.is_enabled(Category::Tests),
        a11y = opts.is_enabled(Category::A11y),
        spec = opts.is_enabled(Category::Spec),
    )
}

pub fn generate_starter_config(root: &Path) -> String {
    let detection = detect_project(root);
    let opts = InitOptions::from_detection(&detection, InitPreset::Standard);
    render_config(&opts)
}

#[derive(Debug, Clone)]
pub struct DoctorIssue {
    pub severity: Severity,
    pub message: String,
}

pub fn validate_config(root: &Path, config: &Config) -> Vec<DoctorIssue> {
    let mut issues = Vec::new();
    let known_rules: std::collections::HashSet<&str> =
        crate::diagnostic::ALL_RULES.iter().map(|r| r.id).collect();
    let known_categories: std::collections::HashSet<&str> =
        Category::ALL.iter().map(|c| c.as_str()).collect();

    for key in config.rules.keys() {
        if !known_rules.contains(key.as_str()) && !known_categories.contains(key.as_str()) {
            issues.push(DoctorIssue {
                severity: Severity::Warning,
                message: format!("unknown rule or category in [rules]: `{}`", key),
            });
        }
    }

    for src in &config.project.sources {
        if src != "." && !root.join(src).exists() {
            issues.push(DoctorIssue {
                severity: Severity::Warning,
                message: format!("project source path does not exist: `{}`", src),
            });
        }
    }

    for t in &config.project.tests {
        if !root.join(t).exists() {
            issues.push(DoctorIssue {
                severity: Severity::Warning,
                message: format!("project test path does not exist: `{}`", t),
            });
        }
    }

    for cat in &config.i18n.catalogs {
        if !root.join(&cat.path).is_file() {
            issues.push(DoctorIssue {
                severity: Severity::Error,
                message: format!("i18n catalog not found: `{}`", cat.path),
            });
        }
    }

    for p in &config.strings.non_ui_line_patterns {
        if let Err(e) = regex::Regex::new(p) {
            issues.push(DoctorIssue {
                severity: Severity::Error,
                message: format!(
                    "invalid regex in strings.non_ui_line_patterns `{}`: {}",
                    p, e
                ),
            });
        }
    }

    for p in &config.logs.logger_patterns {
        if let Err(e) = regex::Regex::new(p) {
            issues.push(DoctorIssue {
                severity: Severity::Error,
                message: format!("invalid regex in logs.logger_patterns `{}`: {}", p, e),
            });
        }
    }

    for p in &config.tests.assertion_patterns {
        if let Err(e) = regex::Regex::new(p) {
            issues.push(DoctorIssue {
                severity: Severity::Error,
                message: format!("invalid regex in tests.assertion_patterns `{}`: {}", p, e),
            });
        }
    }

    for sf in &config.a11y.sensitive_formatters {
        if let Err(e) = regex::Regex::new(&sf.pattern) {
            issues.push(DoctorIssue {
                severity: Severity::Error,
                message: format!(
                    "invalid regex in a11y.sensitive_formatters `{}`: {}",
                    sf.pattern, e
                ),
            });
        }
    }

    for vd in &config.a11y.view_dependencies {
        if let Err(e) = regex::Regex::new(&vd.trigger) {
            issues.push(DoctorIssue {
                severity: Severity::Error,
                message: format!(
                    "invalid regex in a11y.view_dependencies `{}`: {}",
                    vd.trigger, e
                ),
            });
        }
    }

    if let Some(ref spec) = config.spec.spec_file {
        if !root.join(spec).is_file() {
            issues.push(DoctorIssue {
                severity: Severity::Error,
                message: format!("spec file not found: `{}`", spec),
            });
        }
    }

    if let Some([min, max]) = config.design.tint_band {
        if min > max {
            issues.push(DoctorIssue {
                severity: Severity::Error,
                message: format!("design.tint_band min ({}) > max ({})", min, max),
            });
        }
    }

    issues
}
