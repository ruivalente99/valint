# valint

Fast, lightweight, configurable multi-category Swift & Xcode linter and Rust library — driven by `.valintconfig` (TOML).

## Features

- **Fast & lightweight**: single-pass Swift lexer + parallel scanning with `rayon`, zero async runtime.
- **Accurate Swift lexing**: handles `//`, nested `/* /* */ */`, raw strings `#"..."#`, multiline `"""..."""`, nested interpolations `\(...)` (including inner quotes like `?? ""`), regex literals `/.../`, and numeric literals (`0x`, `0b`, `0o`, underscores, scientific).
- **9 categories / 55 rules**: design tokens, `.xcstrings` localization catalogs, hardcoded strings & comment language, logging hygiene, Swift/SwiftUI best practices, magic numbers, test quality, accessibility heuristics, and XcodeGen project specs.
- **Auto-fixer**: `valint fix` cleans `.xcstrings` catalogs (auto comments, live `stale` markers, `%@` twins synced from `%lld` plural/unit entries) while preserving Xcode's exact JSON formatting (`" : "`, 2-space indent, sorted keys).
- **Generic & configurable**: override any rule or category severity (`error` / `warn` / `info` / `off`) in `.valintconfig`, configure custom ignore aliases, and ban specific ignore markers.
- **Multiple output formats**: `cli`, `xcode`, `json`, `github`, and `summary`.

## Installation

From a local checkout:

```sh
cargo install --path .
```

From Git:

```sh
cargo install --git https://github.com/ruivalente99/valint
```

Verify installation:

```sh
valint --version
```

## Quickstart

```sh
valint init     # generate a starter .valintconfig (auto-detects Swift dirs, .xcstrings, project.yml)
valint doctor   # validate .valintconfig paths, rule names, and regexes
valint check    # run all enabled categories
valint fix      # auto-fix localization catalogs
```

## Commands

| Command | Description |
| --- | --- |
| `valint check [PATHS...]` | Run all enabled lint categories (filter with `--only` / `--skip`) |
| `valint design [PATHS...]` | Check design tokens (`spacing:`, `.padding()`, `cornerRadius`, tint band, system colors, prominent tint, raw color literals, fixed fonts) |
| `valint i18n [--fix]` | Check `.xcstrings` catalogs or auto-fix them |
| `valint strings [PATHS...]` | Check hardcoded UI copy, `Text(verbatim:)`, bare `String` passed to localizing APIs, comment language & length, forbidden ignores |
| `valint logs [PATHS...]` | Check raw `print`/`debugPrint`/`NSLog`/`dump`, log language, sensitive interpolations without `.private`, empty logs |
| `valint swift [PATHS...]` | Check `try!`, `as!`, force-unwrap `!`, `fatalError`, empty `catch`, `DispatchQueue.main.async`, `AnyView`, unchecked concurrency, file/func/type length, TODOs |
| `valint numbers [PATHS...]` | Check unexplained magic numbers (ignores constants, enum raw values, subscripts, `#available`, `#Preview`, design calls) |
| `valint tests [PATHS...]` | Check empty tests, missing assertions, `sleep`, disabled/skipped tests, `print`, optional force-unwrap in tests |
| `valint a11y [PATHS...]` | Check unlocalized `.accessibilityLabel`, silent charts, unmasked sensitive values, per-view dependency rules, fixed fonts |
| `valint spec` | Validate XcodeGen `project.yml` silent dropped keys, required target resources, and `PBXResourcesBuildPhase` suffixes |
| `valint fix` | Auto-fix localization catalogs (stale markers, auto comments, `%@` twins) |
| `valint init [--force]` | Generate a starter `.valintconfig` |
| `valint rules [--category CAT] [--format cli\|json]` | List all rules, categories, default severities, and descriptions |
| `valint doctor` | Validate `.valintconfig` paths, rule names, and regexes |

### Global Flags

- `--root <PATH>` — project root directory (defaults to `.`)
- `--config <PATH>` — explicit path to `.valintconfig` (otherwise discovered upward from `--root`)
- `--format <cli|xcode|json|github|summary>` — output format (default `cli`)
- `--strict` — treat warnings as errors
- `--only <cat1,cat2>` / `--skip <cat1,cat2>` — (`check` only) filter categories

## Configuration (`.valintconfig`)

```toml
[project]
sources = ["App", "Widget", "Packages/MyKit/Sources"]
tests = ["Packages/MyKit/Tests", "UITests"]
exclude = ["**/.build/**", "**/.claude/**", "**/Vendor/**"]
ignore_aliases = ["design-ignore"]
forbidden_ignores = ["i18n-ignore"]
strict = false

[rules]
# Override any rule ID or entire category: "error" | "warn" | "info" | "off"
"swift/any-view" = "error"
"swift/force-unwrap" = "error"
"numbers" = "warn"

[design]
enabled = true
paths = ["App", "Widget"]
token_paths = ["Packages/MyKit/Sources/MyDesign/**"]
tint_only_paths = ["Packages/MyKit/Sources/MyDesign/**"]
allowed_spacing = ["0"]
allowed_padding = ["0"]
allowed_radius = []
tint_band = [0.14, 0.19]
tint_token_hint = "Tint / Tone.tint"
spacing_token_hint = "Spacing"
radius_token_hint = "Radius"
system_colors_paths = ["App"]
system_color_hint = "BrandColor.ink1…4"
prominent_requires_tint = true
prominent_tint_hint = "BrandColor.accent"
prominent_window = 3
forbid_raw_hex_colors = true

[i18n]
enabled = true
languages = ["en", "pt"]
forbid_accents_in = ["en"]
allowlist = ["Caixa Geral de Depósitos"]
check_placeholder_parity = true

[[i18n.catalogs]]
path = "App/Resources/Localizable.xcstrings"
check_stale = true
check_orphans = false

[strings]
enabled = true
ui_paths = ["App", "Widget"]
comment_paths = ["App", "Widget", "Tests"]
comment_language = "en"
# max_comment_lines = 4
skip_ui_files = ["Migrations.swift"]
extra_ui_calls = ["EmptyStateView", "AppStrings.localized"]
non_ui_line_patterns = ['\bsql:']

[logs]
enabled = true
forbid_raw_print = true
logger_patterns = ['Logger\(', '\bos_log\b']
log_language = "en"
require_privacy_for_sensitive = true
sensitive_identifiers = ["password", "secret", "token", "iban", "pin"]
forbid_empty_log = true

[swift]
enabled = true
max_file_lines = 400
max_function_lines = 50
max_type_lines = 250
max_params = 8

[numbers]
enabled = true
exclude_paths = ["Packages/MyKit/Sources/MyDesign/**"]
allowed = ["0", "1", "-1", "2", "0.0", "0.5", "1.0", "100", "1000"]
ignore_constants = true
ignore_enum_cases = true
ignore_array_subscripts = true
ignore_design_calls = true

[tests]
enabled = true
paths = ["Tests", "UITests"]
assertion_patterns = []

[a11y]
enabled = true
kit_paths = ["Packages/MyKit/Sources"]
chart_marks = ["SectorMark(", "BarMark(", "LineMark(", "AreaMark(", "PointMark("]

[[a11y.sensitive_formatters]]
pattern = 'MoneyFormatter\.string'
guards = ["maskable", "hidePrivateInfo"]
message = "formatted amount in a11y — route through maskable()"

[[a11y.view_dependencies]]
paths = ["Packages/MyKit/Sources"]
trigger = 'MaskedSpeech\.\w+'
required = '@Environment(\.appLanguage)'
message = "must read \\.appLanguage"

[spec]
enabled = true
spec_file = "project.yml"
pbxproj_file = "MyApp.xcodeproj/project.pbxproj"
allowed_resource_suffixes = [".xcassets", ".xcstrings", ".strings", ".stringsdict", ".png", ".pdf", ".ttf", ".otf"]

[[spec.required_target_resources]]
target = "MyWidget"
path = "App/Resources/Localizable.xcstrings"
```

## Rules Reference

Run `valint rules` (or `valint rules --format json`) for the live list.

### Design (`design`)

| Rule | Default | Description |
| --- | --- | --- |
| `design/raw-spacing` | `error` | Raw numeric `spacing:` literal where a design token should be used |
| `design/raw-padding` | `error` | Raw numeric `.padding(...)` literal where a design token should be used |
| `design/raw-radius` | `error` | Raw numeric `cornerRadius` literal where a design token should be used |
| `design/raw-tint` | `error` | Magic `.opacity(...)` value inside the configured tint band |
| `design/system-color` | `error` | System hierarchy color (`.primary`/`.secondary`/`.tertiary`/`.quaternary`) where a brand ink token is required |
| `design/prominent-missing-tint` | `error` | Prominent button style or `.confirm` role without a nearby `.tint(...)` |
| `design/raw-color-literal` | `warning` | Literal `Color(hex: "...")` / `Color(red: <num>)` / `Color(white: <num>)` / `#colorLiteral(` outside token paths |
| `design/fixed-font-size` | `info` | Fixed-size `.system(size: N)` font (Dynamic Type unaware) |

### Localization Catalogs (`i18n`)

| Rule | Default | Description |
| --- | --- | --- |
| `i18n/catalog-missing` | `error` | Configured catalog file does not exist |
| `i18n/catalog-invalid-json` | `error` | Catalog contains invalid JSON |
| `i18n/missing-translation` | `error` | Key is missing a translation for a required language |
| `i18n/untranslated-state` | `error` | Entry still has `state="new"` |
| `i18n/language-bleed` | `error` | Value in a non-accented language contains Portuguese accents |
| `i18n/odd-percent` | `error` | Format key has an odd number of literal `%` characters |
| `i18n/stale-live-key` | `warning` | Live key referenced in source code is marked `stale` |
| `i18n/placeholder-mismatch` | `warning` | Format specifiers in translation do not match the key |
| `i18n/orphan-key` | `off` | Catalog key is not directly referenced in source files |

### Strings & Comments (`strings`)

| Rule | Default | Description |
| --- | --- | --- |
| `strings/forbidden-ignore` | `error` | Forbidden suppression marker found in comment |
| `strings/comment-language` | `error` | Source comment does not match configured `comment_language` |
| `strings/comment-length` | `warning` | Consecutive comment block exceeds `max_comment_lines` |
| `strings/unlocalized-label` | `error` | User-facing string literal is not present in any catalog |
| `strings/verbatim-static` | `error` | `Text(verbatim: "...")` contains static copy bypassing localization |
| `strings/bare-string-in-localizing-api` | `warning` | Bare `String` variable passed to a localizing SwiftUI API |

### Logging (`logs`)

| Rule | Default | Description |
| --- | --- | --- |
| `logs/raw-print` | `error` | Raw `print`/`debugPrint`/`NSLog`/`dump` call in production code |
| `logs/non-english` | `error` | Logger/diagnostic message does not match `log_language` |
| `logs/sensitive-interpolation` | `warning` | Sensitive identifier interpolated in log without `.private` |
| `logs/empty-message` | `warning` | Empty string literal passed as log message |

### Swift & SwiftUI (`swift`)

| Rule | Default | Description |
| --- | --- | --- |
| `swift/force-try` | `error` | Force-try (`try!`) in production code |
| `swift/force-cast` | `error` | Force-cast (`as!`) in production code |
| `swift/force-unwrap` | `warning` | Force-unwrap (`expr!`) in production code |
| `swift/fatal-error` | `warning` | `fatalError(...)` in production code |
| `swift/empty-catch` | `error` | Empty `catch` block silently swallows errors |
| `swift/dispatch-main` | `warning` | `DispatchQueue.main.async` — prefer `@MainActor` / Swift Concurrency |
| `swift/any-view` | `warning` | `AnyView` type erasure hurts SwiftUI diffing performance |
| `swift/unchecked-concurrency` | `info` | `@unchecked Sendable` or `nonisolated(unsafe)` |
| `swift/file-length` | `warning` | File exceeds `max_file_lines` |
| `swift/function-length` | `warning` | Function body exceeds `max_function_lines` |
| `swift/type-length` | `warning` | Type declaration body exceeds `max_type_lines` |
| `swift/todo-comment` | `info` | `TODO:` / `FIXME:` / `HACK:` comment remaining |

### Magic Numbers (`numbers`)

| Rule | Default | Description |
| --- | --- | --- |
| `numbers/magic-number` | `warning` | Unexplained numeric literal |

### Tests (`tests`)

| Rule | Default | Description |
| --- | --- | --- |
| `tests/empty-test` | `error` | Test function has an empty body |
| `tests/missing-assertion` | `warning` | Test function contains no recognizable assertion |
| `tests/sleep-in-test` | `warning` | Sleep call inside a test |
| `tests/disabled-test` | `info` | Disabled or skipped test (`@Test(.disabled)` / `XCTSkip`) |
| `tests/print-in-test` | `warning` | `print` / `debugPrint` in test code |
| `tests/force-unwrap` | `off` | Force-unwrap `!` inside test code |

### Accessibility (`a11y`)

| Rule | Default | Description |
| --- | --- | --- |
| `a11y/unlocalized-label` | `error` | `.accessibilityLabel("...")` literal is not a catalog key (warning in `kit_paths`) |
| `a11y/silent-chart` | `warning` | File renders chart marks without `.accessibilityLabel` |
| `a11y/unmasked-sensitive-value` | `warning` | Sensitive formatter used in a11y label/value without a guard |
| `a11y/missing-view-dependency` | `error` | View matches trigger without required dependency |
| `a11y/fixed-font-size` | `info` | Fixed-size `.system(size: N)` font |

### XcodeGen Spec (`spec`)

| Rule | Default | Description |
| --- | --- | --- |
| `spec/dropped-target-key` | `error` | Target key silently ignored by `xcodegen dump` |
| `spec/missing-target` | `error` | Target missing from resolved XcodeGen output |
| `spec/missing-required-resource` | `error` | Required resource missing with `buildPhase: resources` |
| `spec/unexpected-bundle-resource` | `error` | Unexpected file suffix in `PBXResourcesBuildPhase` |

## Suppressions

- **Same line**: `// valint-ignore: swift/any-view` (accepts rule ID, category name, `all`, or comma-separated list)
- **Next line**: `// valint-disable-next-line numbers/magic-number`
- **File level**: `// valint-disable swift/file-length`
- **Aliases**: configure legacy markers in `project.ignore_aliases` (e.g. `["design-ignore"]` suppresses `design/*` on that line)
- **Forbidden markers**: list banned comments in `project.forbidden_ignores` (e.g. `["i18n-ignore"]`)

## Xcode Build Phase

```sh
export PATH="$HOME/.cargo/bin:/opt/homebrew/bin:/usr/local/bin:$PATH"
if command -v valint >/dev/null 2>&1; then
  valint check --only i18n,strings,logs --format xcode
else
  echo "warning: valint not installed — skipping build-phase lint"
fi
```

## GitHub Actions

```yaml
- name: Run valint
  run: valint check --format github
```

## Rust Library API

```rust
use std::path::Path;
use valint::{CheckOptions, ValintEngine};

let engine = ValintEngine::from_root(Path::new("."), None)?;
let report = engine.check(&CheckOptions::default());
println!("{} errors, {} warnings", report.error_count(), report.warning_count());
```

## Versioning & License

`valint` follows [Semantic Versioning](https://semver.org/) and [Conventional Commits](https://www.conventionalcommits.org/). See [CHANGELOG.md](CHANGELOG.md) for release notes.

Licensed under the [MIT License](LICENSE).
