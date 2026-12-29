<div align="center">
  <img src="assets/banner.svg" alt="valint — Fast, configurable Swift & Xcode linter" width="760" />

  <p><strong>Fast, lightweight, configurable multi-category Swift &amp; Xcode linter and Rust library.</strong></p>

  <p>
    <a href="https://github.com/ruivalente99/valint/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/ruivalente99/valint/ci.yml?branch=main&label=CI&logo=githubactions&logoColor=white" alt="CI" /></a>
    <a href="https://github.com/ruivalente99/valint/releases"><img src="https://img.shields.io/github/v/release/ruivalente99/valint?label=release&color=F05138" alt="Release" /></a>
    <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-blue.svg" alt="License: MIT" /></a>
    <img src="https://img.shields.io/badge/rust-1.82%2B-orange?logo=rust&logoColor=white" alt="Rust MSRV 1.82+" />
    <img src="https://img.shields.io/badge/Swift_%26_Xcode-ready-F05138?logo=swift&logoColor=white" alt="Swift & Xcode" />
  </p>

  <p>
    <a href="#installation">Install</a> •
    <a href="#interactive-setup-valint-init">Setup Wizard</a> •
    <a href="#commands">Commands</a> •
    <a href="#configuration-valintconfig">Configuration</a> •
    <a href="#rules-reference">Rules (55)</a> •
    <a href="#rust-library-api">Library API</a> •
    <a href="#contributing--community">Contributing</a>
  </p>
</div>

---

## Why valint?

Most Swift linters stop at formatting and style. **`valint`** catches the real shipping bugs across iOS, macOS, and SwiftPM projects in milliseconds — driven by a single `.valintconfig` TOML file:

- **Fast & lightweight**: single-pass Swift lexer + parallel scanning via `rayon`, with zero async runtime.
- **Accurate Swift lexing**: handles `//`, nested `/* /* */ */`, raw strings `#"..."#`, multiline `"""..."""`, nested interpolations `\(...)` (including inner quotes like `?? ""`), regex literals `/.../`, and numeric literals (`0x`, `0b`, `0o`, underscores, scientific).
- **9 categories / 55 rules**: design tokens, `.xcstrings` localization catalogs, hardcoded strings & comment language, logging hygiene, Swift/SwiftUI best practices, magic numbers, test quality, accessibility heuristics, and XcodeGen project specs.
- **Exact `.xcstrings` auto-fixer**: `valint fix` cleans auto comments, removes live `stale` markers, and syncs `%@` twins from `%lld` plural/unit entries while preserving Xcode's exact JSON formatting (`" : "`, 2-space indent, sorted keys).
- **Generic & configurable**: override any rule or category severity (`error` / `warn` / `info` / `off`) in `.valintconfig`, configure legacy ignore aliases, and ban specific suppression markers.
- **Multiple output formats**: `cli` (with inline remediation hints), `xcode`, `json`, `github`, `summary`, and `sarif` (SARIF 2.1.0).
- **CLI + minimal Rust library**: disable the default `cli` feature to embed `valint` without pulling CLI dependencies.

## Installation

### CLI (via Cargo)

From Git:

```sh
cargo install --git https://github.com/ruivalente99/valint
```

From a local checkout:

```sh
cargo install --path .
```

### Prebuilt Binaries (GitHub Releases)

Download the latest archive from [GitHub Releases](https://github.com/ruivalente99/valint/releases):

- **macOS (Apple Silicon / arm64)**: `valint-macos-arm64.tar.gz`
- **macOS (Intel / x86_64)**: `valint-macos-x86_64.tar.gz`
- **Linux (arm64)**: `valint-linux-arm64.tar.gz`
- **Linux (x86_64)**: `valint-linux-x86_64.tar.gz`

Each release also includes `SHA256SUMS.txt` so you can verify downloads before extracting:

```sh
shasum -a 256 -c SHA256SUMS.txt --ignore-missing
tar -xzf valint-macos-arm64.tar.gz
sudo mv valint /usr/local/bin/
```

Verify installation:

```sh
valint --version
```

### Rust Library

Add `valint` to your `Cargo.toml` with default features disabled to skip CLI-only dependencies (`clap`, `cliclack`, `console`, `ctrlc`, `flate2`, `ratatui`, `sha2`, `tar`, `ureq`):

<!-- x-release-please-start-version -->
```toml
[dependencies]
valint = { version = "0.4.0", default-features = false }
```
<!-- x-release-please-end -->

## Quickstart

```sh
valint init     # launch the interactive setup wizard (or pass --yes for CI/defaults)
valint doctor   # validate .valintconfig paths, rule names, and regexes
valint check    # run all enabled categories
valint fix      # auto-fix localization catalogs
```

## Interactive Setup (`valint init`)

Running `valint init` in a terminal launches a full-screen interactive **`ratatui`** setup wizard with a live split-pane `.valintconfig` preview and real-time Doctor validation. It inspects your project layout — detecting Swift source directories, `Packages/*/Sources`, test directories, `.xcstrings` catalogs and their languages, `Package.swift`, `project.yml`, and `*.xcodeproj` — across 5 navigable steps:

1. **Preset** — shows the detected project summary and lets you switch between `Standard`, `Strict`, `Swift Package`, and `Minimal` with instant preview updates.
2. **Paths & Languages** — inline editing (`e`/`i`) for source paths, test paths, and localization languages with live path existence checks (`✓` / `! missing`).
3. **Lint Categories** — checklist of all 9 categories with live active rule tally (`X/9 categories · Y/55 rules active`), `Space` to toggle, `a` all, `n` none, `r` reset.
4. **Options & Extras** — toggle strict mode, optional `.github/workflows/valint.yml` generation, Xcode Build Phase snippet (favoring `.valint/bin/valint`), and overwrite confirmation when `.valintconfig` already exists.
5. **Review & Create** — displays a summary and full Doctor pre-flight report before writing `.valintconfig`.

On wide terminals (`>= 92` columns) the wizard and syntax-highlighted TOML preview sit side by side; on narrower terminals press `Tab` to toggle between them. Use `1`–`5` to jump directly between steps, `PgUp`/`PgDn` (or `Tab` + `↑/↓`) to scroll the preview, and `q` / `Esc` / `Ctrl+C` to cancel cleanly (exit code `130`). It respects `NO_COLOR` and falls back to non-interactive mode when stdin/stdout are not TTYs.

### Presets

| Preset | `strict` | Best for | Behavior |
| --- | --- | --- | --- |
| `standard` | `false` | Most iOS / macOS apps | Enables all detected categories with balanced defaults |
| `strict` | `true` | Mature apps & strict CI | Enables all detected categories, sets `strict = true`, escalates `swift/any-view` and `swift/force-unwrap` to `error`, and `numbers/magic-number` to `warn` |
| `package` | `false` | SwiftPM libraries (`Package.swift`) | Enables `swift`, `logs`, `numbers`, `tests`, `strings`; disables `design`, `a11y`, `spec` (and `i18n` unless catalogs exist) |
| `minimal` | `false` | Gradual adoption | Enables `swift`, `logs`, `tests`; disables `design`, `numbers`, `a11y`, `spec`, `strings` (and `i18n` unless catalogs exist) |

### Non-Interactive Usage

Use `--yes` (`-y`) and `--preset` for scripts or headless setups:

```sh
valint init --yes                       # auto-detected layout with Standard preset
valint init --yes --preset strict       # strict app configuration
valint init --yes --preset package      # SwiftPM package configuration
valint init --yes --preset minimal      # incremental rollout configuration
valint init --yes --force               # overwrite an existing .valintconfig
```

## Managing Configuration & Recommendations (`valint config`)

Inspect, edit, and optimize `.valintconfig` straight from the CLI — preserving comments and formatting via `toml_edit`:

```sh
valint config                                # open the interactive configuration studio (TTY)
valint config show [--format cli|toml|json]  # display active settings and recommendation count
valint config get swift.max_file_lines       # read the effective value of any key
valint config set swift.max_file_lines 350   # update a setting while keeping comments
valint config set project.sources App,Widget # CSV or JSON array syntax for list keys
valint config unset strings.max_comment_lines
valint config rule swift/any-view error      # override a rule or category (reset to remove)
valint config enable design a11y             # enable one or more categories
valint config disable numbers                # disable one or more categories
valint config recommend                      # show prioritized project recommendations
valint config recommend --apply              # pick & apply recommendations interactively
valint config recommend --apply --yes        # apply all recommendations without prompting
```

Recommendations detect missing/stale paths, unconfigured `.xcstrings` catalogs & languages, `project.yml` / `.xcodeproj` files, SwiftUI vs pure SwiftPM projects, logging privacy gaps, and clean repositories ready for `project.strict = true`.

## Upgrading (`valint upgrade`)

Upgrade a global installation or install/upgrade a pinned project-local binary at `<root>/.valint/bin/valint`:

```sh
valint upgrade --check                  # check whether a newer release is available
valint upgrade --global                 # upgrade the global valint binary
valint upgrade --local                  # install/upgrade ./.valint/bin/valint
valint upgrade --local --version 0.4.0  # pin a specific version locally
valint upgrade --dir ~/.local/bin       # install to a custom directory
valint upgrade --method cargo --global  # build and install via cargo install
```

In `--method auto` (default), `valint upgrade` downloads the matching prebuilt tarball from GitHub Releases, verifies its digest against `SHA256SUMS.txt` when present, extracts `valint`, installs it atomically with mode `0755`, and verifies `<bin> --version` — falling back to `cargo install` on platforms without prebuilt archives. Homebrew-managed installations (`/Cellar/valint/`) are detected and guarded unless `--force` or `--local` is passed.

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
| `valint init [-y\|--yes] [--preset <NAME>] [--force]` | Launch interactive setup wizard or generate `.valintconfig` (`standard` \| `strict` \| `package` \| `minimal`) |
| `valint config [show\|get\|set\|unset\|rule\|enable\|disable\|recommend]` | Open interactive config studio, edit settings (preserving comments), or apply smart recommendations |
| `valint rules [--category CAT] [--format cli\|json]` | List all rules, categories, default severities, and descriptions |
| `valint doctor` | Validate `.valintconfig` paths, rule names, and regexes |
| `valint upgrade [-g\|--global\|-l\|--local] [--check] [--version <VER>] [--dir <PATH>] [--method <auto\|release\|cargo>] [--force] [-y\|--yes]` | Upgrade global or project-local (`<root>/.valint/bin/valint`) binary with SHA-256 verification and Cargo fallback |

### Global Flags

- `--root <PATH>` — project root directory (defaults to `.`)
- `--config <PATH>` — explicit path to `.valintconfig` (otherwise discovered upward from `--root`)
- `--format <cli|xcode|json|github|summary|sarif>` — output format (default `cli`; `cli` renders diagnostic hints inline as `  hint: <text>`, and `sarif` emits SARIF 2.1.0 JSON)
- `--strict` — treat warnings as errors
- `--baseline <PATH>` — filter out diagnostics recorded in a baseline JSON file (matched by `(path, rule, message)` with multiplicity so line shifts do not break baselines)
- `--write-baseline <PATH>` — write current diagnostics to a baseline JSON file and exit `0`
- `--cache` — enable incremental disk caching at `<root>/.valintcache`
- `--cache-path <PATH>` — explicit path to the incremental disk cache file (implies `--cache`)
- `--changed` — lint only git-modified and untracked Swift files
- `--since <REF>` — lint only Swift files changed since a git ref (e.g. `origin/main`); can be combined with `--changed`
- `--use-script-input-files` — read Swift input paths from Xcode `SCRIPT_INPUT_FILE_*` / `SCRIPT_INPUT_FILE_LIST_*` environment variables
- `--jobs <N>` — number of worker threads for Rayon parallel scanning (must be >= 1)
- `--stdin` — read Swift source code from stdin (lints in-memory via `ValintEngine::check_source`)
- `--stdin-filename <PATH>` — virtual filename relative to `--root` when using `--stdin` (defaults to `stdin.swift`; omits configured path-scoping filters when unset)
- `--only <cat1,cat2>` / `--skip <cat1,cat2>` — (`check` only) filter categories

> **Note:** `--format xcode` intentionally exits `0` so Xcode Build Phases can surface inline warnings/errors cleanly without aborting unrelated build steps.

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
if [ -x "$SRCROOT/.valint/bin/valint" ]; then
  "$SRCROOT/.valint/bin/valint" check --format xcode --root "$SRCROOT"
elif command -v valint >/dev/null 2>&1; then
  valint check --only i18n,strings,logs --format xcode
else
  echo "warning: valint not installed — run: valint upgrade --local"
fi
```

## GitHub Actions

```yaml
- name: Run valint
  run: valint check --format github
```

## Rust Library API

Core types and helpers are re-exported directly from the crate root:

`ValintEngine` (including `ValintEngine::check_source` for in-memory linting), `CheckOptions`, `CheckReport`, `Config`, `DoctorIssue`, `CONFIG_FILE_NAME`, `Category`, `Diagnostic`, `RuleMeta`, `Severity`, `ALL_RULES`, `OutputFormat`, `format_diagnostics`, `FixStats`, `Baseline`, `LintCache`, `check_with_cache`, and `CacheStats`.

```rust
use std::path::Path;
use valint::{format_diagnostics, CheckOptions, OutputFormat, ValintEngine};

let engine = ValintEngine::from_root(Path::new("."), None)?;
let report = engine.check(&CheckOptions::default());

print!(
    "{}",
    format_diagnostics(
        &report.diagnostics,
        OutputFormat::Summary,
        &engine.root,
        report.files_scanned,
        report.elapsed,
    )
);
```

See [examples/basic_check.rs](examples/basic_check.rs) for a complete runnable example:

```sh
cargo run --example basic_check -- .
```

## Contributing & Community

Contributions, bug reports, and new lint rule proposals are welcome!

- [Contributing Guide](CONTRIBUTING.md) — setup, architecture, adding rules, and quality gates
- [AGENTS.md](AGENTS.md) — invariants and verification matrix for AI coding agents
- [Code of Conduct](CODE_OF_CONDUCT.md) — community expectations (Contributor Covenant v2.1)
- [Security Policy](SECURITY.md) — private vulnerability reporting via GitHub Security Advisories
- [Changelog](CHANGELOG.md) — release history and notable changes

## Versioning & License

`valint` follows [Semantic Versioning](https://semver.org/) and [Conventional Commits](https://www.conventionalcommits.org/).

Licensed under the [MIT License](LICENSE).
