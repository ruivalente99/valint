# AGENTS.md

High-signal engineering guide for AI coding agents working on **valint** — a fast, lightweight, configurable multi-category Swift & Xcode linter and Rust library.

## Project Overview & Repository Map

`valint` has zero async runtime, uses a single-pass Swift lexer + `rayon` parallel file scanning, and ships both a CLI binary and a Rust library (with CLI dependencies gated behind the optional default `cli` feature).

| Path | Responsibility |
| --- | --- |
| `src/lib.rs` | Crate-root rustdocs, public re-exports (`ValintEngine`, `CheckOptions`, `CheckReport`, `Config`, `DoctorIssue`, `CONFIG_FILE_NAME`, `Category`, `Diagnostic`, `RuleMeta`, `Severity`, `ALL_RULES`, `OutputFormat`, `format_diagnostics`, `FixStats`), engine orchestration |
| `src/main.rs` | CLI entrypoint (`clap`, gated behind `cli` feature) |
| `src/init.rs` | Interactive `valint init` entrypoint and non-TTY fallback (`cli` feature) |
| `src/init_tui.rs` | Full-screen `ratatui` interactive setup wizard with live TOML preview & doctor checks (`cli` feature) |
| `src/upgrade.rs` | `valint upgrade` global/local self-updater with GitHub Releases SHA-256 verification & Cargo fallback (`cli` feature) |
| `src/config_cli.rs` | Interactive `valint config` studio and subcommands (`cli` feature, non-TTY fallback) |
| `src/config.rs` | `.valintconfig` TOML schema, upward discovery, `detect_project`, `InitPreset`, `InitOptions`, `render_config`, `generate_starter_config`, `validate_config` |
| `src/config_ops.rs` | Comment-preserving `toml_edit` config editor (`get`/`set`/`unset`, rule/category toggles, `ConfigPatch`) and smart `recommend_config` engine |
| `src/diagnostic.rs` | `Severity`, `Category`, `Diagnostic`, `RuleMeta`, `ALL_RULES`, `rule_default_severity` |
| `src/files.rs` | Glob compilation, directory/glob matching, parallel Swift discovery & loading |
| `src/format.rs` | Output formatters (`Cli`, `Xcode`, `Json`, `Github`, `Summary`) |
| `src/lang.rs` | Language detection heuristics (accent checks, stop-word lists) |
| `src/lexer.rs` | Single-pass Swift lexer, token model, `Suppressions` parser |
| `src/checkers/*.rs` | Category checkers: `design`, `i18n`, `strings`, `logs`, `swift`, `numbers`, `tests`, `a11y`, `spec` |
| `examples/basic_check.rs` | Standalone Rust library usage example |
| `tests/integration.rs` | End-to-end checker, lexer, suppression, and `.xcstrings` fixer tests |
| `tests/cli_init.rs` | Project detection, preset rendering, and `valint init` CLI tests |
| `tests/cli_upgrade.rs` | `valint upgrade` CLI flag, validation, and mock release server SHA-256 tests (`cli` feature) |
| `tests/cli_config.rs` | `config_ops` comment-preserving edit/recommendation tests and `valint config` CLI tests |
| `tests/library_api.rs` | Crate-root re-exports, `ValintEngine`, `ALL_RULES`, and formatter tests |
| `assets/` | Brand SVGs (`icon.svg`, `banner.svg`) |
| `release-please-config.json`, `.release-please-manifest.json` | Automated SemVer & `CHANGELOG.md` release config (`release-please`) |
| `.github/` | CI/Release workflows, issue forms, PR template, Dependabot config |

## Non-Negotiable Invariants

1. **Single-pass Swift lexer (`src/lexer.rs`)**: Do not replace token-based analysis with naive regexes over raw file text. The lexer correctly handles `//`, nested `/* /* */ */`, raw strings `#"..."#`, multiline strings `"""..."""`, nested interpolations `\(...)` (including inner quotes like `?? ""`), regex literals `/.../`, and numeric literals.
2. **Deterministic diagnostic ordering**: `ValintEngine::check` always sorts diagnostics by `(path, line, col, rule)`. Keep output deterministic across parallel `rayon` runs.
3. **Exact Xcode `.xcstrings` JSON formatting**: `valint fix` must preserve Xcode's exact format: `" : "` key/value separator, 2-space indentation, and sorted keys. Do not swap the custom serializer for plain `serde_json::to_string_pretty`.
4. **`ALL_RULES` is the single source of truth**: Every rule ID, category, default severity, and description lives in `ALL_RULES` (`src/diagnostic.rs`). Never emit an unregistered rule ID.
5. **Inline suppression markers**: Checkers must honor `file.suppressions.is_suppressed(line, rule_id, category)`, supporting:
   - `// valint-ignore: <rule|category|all>` (same line)
   - `// valint-disable-next-line <rule|category|all>` (next line)
   - `// valint-disable <rule|category|all>` (file level)
   - Configured `project.ignore_aliases` and `project.forbidden_ignores`
6. **`cli` Cargo feature boundary**: `default = ["cli"]` enables CLI-only crates (`clap`, `cliclack`, `console`, `ctrlc`, `flate2`, `ratatui`, `sha2`, `tar`, `ureq`) and `[[bin]]` uses `required-features = ["cli"]`. Library modules (`src/lib.rs`, `src/config.rs`, `src/config_ops.rs`, `src/diagnostic.rs`, `src/format.rs`, `src/lexer.rs`, `src/files.rs`, `src/lang.rs`, `src/checkers/*`) must never import CLI-only dependencies so `cargo test --no-default-features --lib` always compiles and passes.
7. **Backwards compatibility**: Keep `#[serde(default)]` on all config structs, keep existing `pub mod` exports in `src/lib.rs`, keep `generate_starter_config` working, and do not break JSON output schemas (`--format json` on `check` and `rules`).

## Verification Command Matrix

Run every relevant check before finishing:

| Command | What it verifies |
| --- | --- |
| `cargo fmt --check` | Formatting matches `rustfmt` defaults |
| `cargo clippy --all-targets -- -D warnings` | Zero compiler/clippy warnings across lib, bin, tests, examples |
| `cargo test` | Unit, integration, CLI init, library API, and doc tests |
| `cargo test --no-default-features --lib` | Library compiles and passes without CLI dependencies |
| `cargo test --doc` | Crate-level and API rustdoc examples compile and pass |
| `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps` | Zero broken intra-doc links or rustdoc warnings |
| `cargo build --examples` | Library examples compile cleanly |

## Common Modification Recipes

### Adding or Modifying a Lint Rule

1. Register or update `RuleMeta` in `ALL_RULES` (`src/diagnostic.rs`).
2. Add config fields with `#[serde(default)]` + defaults in `src/config.rs` (if configurable), and validate regexes/bounds/paths in `validate_config`.
3. Implement detection in `src/checkers/<category>.rs`, checking `config.severity_for(rule_id, category)` and `file.suppressions.is_suppressed(line, rule_id, category)`.
4. Add positive, negative, and suppression tests in `tests/integration.rs`.
5. Update the Rules Reference table in `README.md` (use a Conventional Commit message — `CHANGELOG.md` is generated automatically by `release-please`).

### Adding or Modifying a Checker Category

1. Add variant to `Category`, `Category::ALL`, `Category::as_str`, and `Category::parse` in `src/diagnostic.rs`.
2. Add config struct to `Config`, update `is_category_enabled` and `effective_*_paths` in `src/config.rs`, and wire `collect_all_dirs` + `check` in `src/lib.rs`.
3. Export `src/checkers/<category>.rs` in `src/checkers/mod.rs`.
4. Add the subcommand in `src/main.rs` and include it in `src/init.rs` presets if applicable.

### Modifying CLI Commands or `valint init`

1. Keep `Commands` parsing and exit codes backwards-compatible (`0` clean, `1` lint/init/doctor errors, `2` usage/config parse errors).
2. Keep `src/init.rs` usable in non-TTY environments and with `--yes` / `-y` / `--preset` / `--force`.
3. Respect `NO_COLOR` and TTY detection for ANSI styling.
4. Update `tests/cli_init.rs` and `README.md`.

## Common Pitfalls

- **`OutputFormat::Xcode` exits `0` by design**: In `src/main.rs`, `--format xcode` always returns `ExitCode::SUCCESS` so Xcode Build Phases surface inline diagnostics cleanly without aborting unrelated build steps. Do not "fix" this to return `1`.
- **Regex validation belongs in `validate_config`**: Any new regex config field in `src/config.rs` must be compiled and checked inside `validate_config` so `valint doctor` catches invalid patterns early.
- **Non-TTY fallback in `valint init`**: Interactive prompts must only run when `!yes && stdin.is_terminal() && stdout.is_terminal()`. When piped or run in CI, `init` must fall back cleanly to non-interactive mode (still failing with exit code `1` if `.valintconfig` exists without `--force`).
- **Scope discipline for rule counts**: Whenever adding/removing rules in `ALL_RULES`, update the rule count mentioned in `README.md` and verify `tests/library_api.rs` stays in sync.
- **Nested interpolations & raw strings**: Test new string/log/a11y rules against `#"..."#`, `"""..."""`, and `"\(a ?? "")"` inputs so lexer edge cases never regress.
