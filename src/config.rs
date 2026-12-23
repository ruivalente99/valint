use crate::diagnostic::{rule_default_severity, Category, Severity};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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

pub fn generate_starter_config(root: &Path) -> String {
    let mut sources = Vec::new();
    for candidate in ["App", "Sources", "Widget", "Shared"] {
        if root.join(candidate).is_dir() {
            sources.push(format!("\"{}\"", candidate));
        }
    }
    if sources.is_empty() {
        sources.push("\".\"".to_string());
    }

    let mut tests = Vec::new();
    for candidate in ["Tests", "UITests"] {
        if root.join(candidate).is_dir() {
            tests.push(format!("\"{}\"", candidate));
        }
    }

    let mut catalogs = Vec::new();
    for entry in walkdir::WalkDir::new(root)
        .max_depth(4)
        .into_iter()
        .filter_map(Result::ok)
    {
        if entry.file_type().is_file() {
            if let Some(ext) = entry.path().extension() {
                if ext == "xcstrings" {
                    if let Ok(rel) = entry.path().strip_prefix(root) {
                        catalogs.push(rel.to_string_lossy().to_string());
                    }
                }
            }
        }
    }
    catalogs.sort();

    let spec_file = if root.join("project.yml").is_file() {
        "spec_file = \"project.yml\"".to_string()
    } else {
        "# spec_file = \"project.yml\"".to_string()
    };

    let catalog_block = if catalogs.is_empty() {
        "# [[i18n.catalogs]]\n# path = \"App/Resources/Localizable.xcstrings\"\n# check_stale = true".to_string()
    } else {
        catalogs
            .iter()
            .map(|c| {
                let stale = c.contains("Localizable");
                format!(
                    "[[i18n.catalogs]]\npath = \"{}\"\ncheck_stale = {}",
                    c, stale
                )
            })
            .collect::<Vec<_>>()
            .join("\n\n")
    };

    format!(
        r#"# valint configuration — https://github.com/ruivalente99/valint

[project]
sources = [{sources}]
tests = [{tests}]
exclude = ["**/.build/**", "**/.git/**", "**/DerivedData/**", "**/Pods/**", "**/Carthage/**"]
# ignore_aliases = ["design-ignore"]
# forbidden_ignores = ["i18n-ignore"]
strict = false

[rules]
# Override any rule or entire category: "error" | "warn" | "info" | "off"
# "swift/any-view" = "warn"
# "numbers/magic-number" = "warn"
# "design/raw-color-literal" = "warn"

[design]
enabled = true
allowed_spacing = ["0"]
allowed_padding = ["0"]
# tint_band = [0.14, 0.19]
# prominent_requires_tint = true

[i18n]
enabled = true
languages = ["en"]
forbid_accents_in = ["en"]
check_placeholder_parity = true

{catalog_block}

[strings]
enabled = true
# comment_language = "en"
# max_comment_lines = 4

[logs]
enabled = true
forbid_raw_print = true
# log_language = "en"
require_privacy_for_sensitive = true
forbid_empty_log = true

[swift]
enabled = true
max_file_lines = 400
max_function_lines = 50
max_type_lines = 250
max_params = 8

[numbers]
enabled = true
allowed = ["0", "1", "-1", "2", "0.0", "0.5", "1.0", "100", "1000"]
ignore_constants = true
ignore_enum_cases = true
ignore_array_subscripts = true
ignore_design_calls = true

[tests]
enabled = true

[a11y]
enabled = true

[spec]
enabled = true
{spec_file}
"#,
        sources = sources.join(", "),
        tests = tests.join(", "),
    )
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
