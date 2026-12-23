use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Off,
    Info,
    #[serde(alias = "warn")]
    Warning,
    #[serde(alias = "err")]
    Error,
}

impl Severity {
    pub fn as_str(self) -> &'static str {
        match self {
            Severity::Off => "off",
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }

    pub fn cli_tag(self) -> &'static str {
        match self {
            Severity::Off => "OFF",
            Severity::Info => "INFO",
            Severity::Warning => "WARN",
            Severity::Error => "FAIL",
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Category {
    Design,
    I18n,
    Strings,
    Logs,
    Swift,
    Numbers,
    Tests,
    A11y,
    Spec,
}

impl Category {
    pub const ALL: &'static [Category] = &[
        Category::Design,
        Category::I18n,
        Category::Strings,
        Category::Logs,
        Category::Swift,
        Category::Numbers,
        Category::Tests,
        Category::A11y,
        Category::Spec,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Category::Design => "design",
            Category::I18n => "i18n",
            Category::Strings => "strings",
            Category::Logs => "logs",
            Category::Swift => "swift",
            Category::Numbers => "numbers",
            Category::Tests => "tests",
            Category::A11y => "a11y",
            Category::Spec => "spec",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "design" | "tokens" | "design-tokens" => Some(Category::Design),
            "i18n" | "translations" | "xcstrings" => Some(Category::I18n),
            "strings" | "hardcoded" | "copy" | "comments" => Some(Category::Strings),
            "logs" | "log" | "logging" => Some(Category::Logs),
            "swift" | "best-practices" | "swiftui" => Some(Category::Swift),
            "numbers" | "magic-numbers" | "magic" => Some(Category::Numbers),
            "tests" | "test" | "testing" => Some(Category::Tests),
            "a11y" | "accessibility" => Some(Category::A11y),
            "spec" | "xcodegen" | "project" => Some(Category::Spec),
            _ => None,
        }
    }
}

impl fmt::Display for Category {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagnostic {
    pub path: PathBuf,
    pub line: usize,
    pub col: usize,
    pub rule: String,
    pub category: Category,
    pub severity: Severity,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl Diagnostic {
    pub fn new(
        path: impl Into<PathBuf>,
        line: usize,
        col: usize,
        rule: impl Into<String>,
        category: Category,
        severity: Severity,
        message: impl Into<String>,
    ) -> Self {
        Self {
            path: path.into(),
            line,
            col,
            rule: rule.into(),
            category,
            severity,
            message: message.into(),
            hint: None,
        }
    }

    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

#[derive(Debug, Clone, Copy, Serialize)]
pub struct RuleMeta {
    pub id: &'static str,
    pub category: Category,
    pub default_severity: Severity,
    pub description: &'static str,
}

pub const ALL_RULES: &[RuleMeta] = &[
    // Design tokens
    RuleMeta {
        id: "design/raw-spacing",
        category: Category::Design,
        default_severity: Severity::Error,
        description: "Raw numeric `spacing:` literal where a design token should be used",
    },
    RuleMeta {
        id: "design/raw-padding",
        category: Category::Design,
        default_severity: Severity::Error,
        description: "Raw numeric `.padding(...)` literal where a design token should be used",
    },
    RuleMeta {
        id: "design/raw-radius",
        category: Category::Design,
        default_severity: Severity::Error,
        description: "Raw numeric `cornerRadius` literal where a design token should be used",
    },
    RuleMeta {
        id: "design/raw-tint",
        category: Category::Design,
        default_severity: Severity::Error,
        description: "Magic `.opacity(...)` value inside the configured tint band",
    },
    RuleMeta {
        id: "design/system-color",
        category: Category::Design,
        default_severity: Severity::Error,
        description: "System hierarchy color (.primary/.secondary/.tertiary/.quaternary) where a brand ink token is required",
    },
    RuleMeta {
        id: "design/prominent-missing-tint",
        category: Category::Design,
        default_severity: Severity::Error,
        description: "Prominent button style or .confirm role without a nearby .tint(...)",
    },
    RuleMeta {
        id: "design/raw-color-literal",
        category: Category::Design,
        default_severity: Severity::Warning,
        description: "Raw Color(hex:)/Color(red:)/#colorLiteral outside design-token definitions",
    },
    RuleMeta {
        id: "design/fixed-font-size",
        category: Category::Design,
        default_severity: Severity::Info,
        description: "Fixed-size `.system(size: N)` font (Dynamic Type unaware)",
    },
    // i18n catalogs
    RuleMeta {
        id: "i18n/catalog-missing",
        category: Category::I18n,
        default_severity: Severity::Error,
        description: "Configured localization catalog file does not exist",
    },
    RuleMeta {
        id: "i18n/catalog-invalid-json",
        category: Category::I18n,
        default_severity: Severity::Error,
        description: "Localization catalog contains invalid JSON",
    },
    RuleMeta {
        id: "i18n/missing-translation",
        category: Category::I18n,
        default_severity: Severity::Error,
        description: "Catalog key is missing a translation for a required language",
    },
    RuleMeta {
        id: "i18n/untranslated-state",
        category: Category::I18n,
        default_severity: Severity::Error,
        description: "Catalog entry still has state=\"new\"",
    },
    RuleMeta {
        id: "i18n/language-bleed",
        category: Category::I18n,
        default_severity: Severity::Error,
        description: "Translation value in a non-accented language (e.g. en) contains Portuguese accents",
    },
    RuleMeta {
        id: "i18n/odd-percent",
        category: Category::I18n,
        default_severity: Severity::Error,
        description: "Format key contains an odd number of literal `%` characters",
    },
    RuleMeta {
        id: "i18n/stale-live-key",
        category: Category::I18n,
        default_severity: Severity::Warning,
        description: "Live key referenced in source code is marked `stale` (run `valint fix`)",
    },
    RuleMeta {
        id: "i18n/placeholder-mismatch",
        category: Category::I18n,
        default_severity: Severity::Warning,
        description: "Translation format specifiers do not match the source key",
    },
    RuleMeta {
        id: "i18n/orphan-key",
        category: Category::I18n,
        default_severity: Severity::Off,
        description: "Catalog key does not appear to be referenced in source files",
    },
    // Strings & comments
    RuleMeta {
        id: "strings/forbidden-ignore",
        category: Category::Strings,
        default_severity: Severity::Error,
        description: "Forbidden suppression marker found in comment",
    },
    RuleMeta {
        id: "strings/comment-language",
        category: Category::Strings,
        default_severity: Severity::Error,
        description: "Source comment does not match the configured language",
    },
    RuleMeta {
        id: "strings/comment-length",
        category: Category::Strings,
        default_severity: Severity::Warning,
        description: "Consecutive comment block exceeds configured line limit",
    },
    RuleMeta {
        id: "strings/unlocalized-label",
        category: Category::Strings,
        default_severity: Severity::Error,
        description: "User-facing string literal is not present in any localization catalog",
    },
    RuleMeta {
        id: "strings/verbatim-static",
        category: Category::Strings,
        default_severity: Severity::Error,
        description: "`Text(verbatim: ...)` contains static copy that bypasses localization",
    },
    RuleMeta {
        id: "strings/bare-string-in-localizing-api",
        category: Category::Strings,
        default_severity: Severity::Warning,
        description: "Bare `String` variable passed directly to a localizing SwiftUI API",
    },
    // Logs
    RuleMeta {
        id: "logs/raw-print",
        category: Category::Logs,
        default_severity: Severity::Error,
        description: "Raw `print`/`debugPrint`/`NSLog`/`dump` call in production code",
    },
    RuleMeta {
        id: "logs/non-english",
        category: Category::Logs,
        default_severity: Severity::Error,
        description: "Logger or diagnostic message does not match the configured language",
    },
    RuleMeta {
        id: "logs/sensitive-interpolation",
        category: Category::Logs,
        default_severity: Severity::Warning,
        description: "Potentially sensitive identifier interpolated in log without `.private` privacy",
    },
    RuleMeta {
        id: "logs/empty-message",
        category: Category::Logs,
        default_severity: Severity::Warning,
        description: "Empty string literal passed as log message",
    },
    // Swift best practices
    RuleMeta {
        id: "swift/force-try",
        category: Category::Swift,
        default_severity: Severity::Error,
        description: "Force-try (`try!`) in production code",
    },
    RuleMeta {
        id: "swift/force-cast",
        category: Category::Swift,
        default_severity: Severity::Error,
        description: "Force-cast (`as!`) in production code",
    },
    RuleMeta {
        id: "swift/force-unwrap",
        category: Category::Swift,
        default_severity: Severity::Warning,
        description: "Force-unwrap (`expr!`) in production code",
    },
    RuleMeta {
        id: "swift/fatal-error",
        category: Category::Swift,
        default_severity: Severity::Warning,
        description: "`fatalError(...)` in production code",
    },
    RuleMeta {
        id: "swift/empty-catch",
        category: Category::Swift,
        default_severity: Severity::Error,
        description: "Empty `catch` block silently swallows errors",
    },
    RuleMeta {
        id: "swift/dispatch-main",
        category: Category::Swift,
        default_severity: Severity::Warning,
        description: "`DispatchQueue.main.async` — prefer Swift Concurrency / `@MainActor`",
    },
    RuleMeta {
        id: "swift/any-view",
        category: Category::Swift,
        default_severity: Severity::Warning,
        description: "`AnyView` type erasure hurts SwiftUI diffing performance",
    },
    RuleMeta {
        id: "swift/unchecked-concurrency",
        category: Category::Swift,
        default_severity: Severity::Info,
        description: "`@unchecked Sendable` or `nonisolated(unsafe)` bypasses compiler data-race checks",
    },
    RuleMeta {
        id: "swift/file-length",
        category: Category::Swift,
        default_severity: Severity::Warning,
        description: "Swift file exceeds configured max line count",
    },
    RuleMeta {
        id: "swift/function-length",
        category: Category::Swift,
        default_severity: Severity::Warning,
        description: "Function body exceeds configured max line count",
    },
    RuleMeta {
        id: "swift/type-length",
        category: Category::Swift,
        default_severity: Severity::Warning,
        description: "Type declaration body exceeds configured max line count",
    },
    RuleMeta {
        id: "swift/todo-comment",
        category: Category::Swift,
        default_severity: Severity::Info,
        description: "TODO/FIXME/HACK marker left in comment",
    },
    // Magic numbers
    RuleMeta {
        id: "numbers/magic-number",
        category: Category::Numbers,
        default_severity: Severity::Warning,
        description: "Unexplained numeric literal — extract a named constant",
    },
    // Tests
    RuleMeta {
        id: "tests/empty-test",
        category: Category::Tests,
        default_severity: Severity::Error,
        description: "Test function has an empty body",
    },
    RuleMeta {
        id: "tests/missing-assertion",
        category: Category::Tests,
        default_severity: Severity::Warning,
        description: "Test function contains no recognizable assertion",
    },
    RuleMeta {
        id: "tests/sleep-in-test",
        category: Category::Tests,
        default_severity: Severity::Warning,
        description: "Blocking or timed sleep inside a test causes slow or flaky suites",
    },
    RuleMeta {
        id: "tests/disabled-test",
        category: Category::Tests,
        default_severity: Severity::Info,
        description: "Disabled or skipped test found",
    },
    RuleMeta {
        id: "tests/print-in-test",
        category: Category::Tests,
        default_severity: Severity::Warning,
        description: "`print`/`debugPrint` left inside test code",
    },
    RuleMeta {
        id: "tests/force-unwrap",
        category: Category::Tests,
        default_severity: Severity::Off,
        description: "Force-unwrap (`expr!`) inside test code",
    },
    // Accessibility
    RuleMeta {
        id: "a11y/unlocalized-label",
        category: Category::A11y,
        default_severity: Severity::Error,
        description: "`.accessibilityLabel(\"...\")` literal is not a catalog key",
    },
    RuleMeta {
        id: "a11y/silent-chart",
        category: Category::A11y,
        default_severity: Severity::Warning,
        description: "File renders chart marks without setting `.accessibilityLabel`",
    },
    RuleMeta {
        id: "a11y/unmasked-sensitive-value",
        category: Category::A11y,
        default_severity: Severity::Warning,
        description: "Sensitive formatter used in accessibility label/value without a privacy guard",
    },
    RuleMeta {
        id: "a11y/missing-view-dependency",
        category: Category::A11y,
        default_severity: Severity::Error,
        description: "View matches a configured trigger without declaring its required dependency",
    },
    RuleMeta {
        id: "a11y/fixed-font-size",
        category: Category::A11y,
        default_severity: Severity::Info,
        description: "Fixed-size `.system(size: N)` font (Dynamic Type unaware)",
    },
    // XcodeGen project spec
    RuleMeta {
        id: "spec/dropped-target-key",
        category: Category::Spec,
        default_severity: Severity::Error,
        description: "Target key in XcodeGen spec is silently ignored by `xcodegen dump`",
    },
    RuleMeta {
        id: "spec/missing-target",
        category: Category::Spec,
        default_severity: Severity::Error,
        description: "Target in spec file is missing from resolved XcodeGen output",
    },
    RuleMeta {
        id: "spec/missing-required-resource",
        category: Category::Spec,
        default_severity: Severity::Error,
        description: "Target does not carry a required resource with buildPhase=resources",
    },
    RuleMeta {
        id: "spec/unexpected-bundle-resource",
        category: Category::Spec,
        default_severity: Severity::Error,
        description: "Copy Bundle Resources phase contains a file with an unexpected extension",
    },
];

pub fn rule_default_severity(rule_id: &str) -> Severity {
    ALL_RULES
        .iter()
        .find(|r| r.id == rule_id)
        .map(|r| r.default_severity)
        .unwrap_or(Severity::Warning)
}
