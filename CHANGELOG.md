# Changelog

All notable changes to this project will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [Unreleased]

## [0.1.0] - 2026-12-23

### Added
- Rust library (`valint`) and CLI binary with 55 rules across 9 categories: `design`, `i18n`, `strings`, `logs`, `swift`, `numbers`, `tests`, `a11y`, and `spec`.
- Single-pass Swift lexer supporting line comments, nested block comments (`/* /* */ */`), raw strings (`#"..."#`), multiline strings (`"""..."""`), nested string interpolations (`\(...)`), regex literals (`/.../`), and numeric literals.
- Parallel file discovery and lexing via `rayon`, `walkdir`, and `globset`.
- Generic `.valintconfig` (TOML) configuration with upward auto-discovery, per-rule and per-category severity overrides under `[rules]`, suppression aliases, and forbidden ignore markers.
- `valint i18n` validation and `valint fix` auto-fixer for Xcode `.xcstrings` catalogs (strips auto comments and live `stale` markers, syncs `%@` twins from `%lld` plural/unit entries, preserves Xcode JSON `" : "` formatting with 2-space indent and sorted keys).
- Token-reconstructed string literal extraction in `strings` to accurately handle nested quotes inside Swift interpolations (e.g. `?? ""`).
- Inline suppressions: `// valint-ignore: <rule|category|all>`, `// valint-disable-next-line`, and file-level `// valint-disable`.
- Commands: `check`, `design`, `i18n`, `strings`, `logs`, `swift`, `numbers`, `tests`, `a11y`, `spec`, `fix`, `init`, `rules`, and `doctor`.
- Output formats: `cli`, `xcode`, `json`, `github`, and `summary`.
- Refined `design/raw-color-literal` to match only literal color arguments (quoted hex strings, numeric `red:`/`white:`, and `#colorLiteral(`), avoiding false positives on dynamic variables like `Color(hex: member.color)`.
- Interactive `valint init` setup wizard with project auto-detection (Swift source directories, `Packages/*/Sources`, tests, `.xcstrings` catalogs & languages, `Package.swift`, `project.yml`, `*.xcodeproj`), presets (`standard`, `strict`, `package`, `minimal`), non-interactive `--yes` / `-y` flag, optional `.github/workflows/valint.yml` generation, Xcode Build Phase snippet, and post-init doctor validation.
- Optional default `cli` Cargo feature (`default = ["cli"]`) gating CLI-only dependencies so library consumers can depend on `valint = { version = "0.1", default-features = false }`.
- Crate-level rustdocs, public API doc comments, crate-root re-exports (`ValintEngine`, `CheckOptions`, `CheckReport`, `Config`, `DoctorIssue`, `CONFIG_FILE_NAME`, `Category`, `Diagnostic`, `RuleMeta`, `Severity`, `ALL_RULES`, `OutputFormat`, `format_diagnostics`, `FixStats`), `examples/basic_check.rs`, and `tests/library_api.rs`.
- Brand assets: `assets/icon.svg` and `assets/banner.svg`.
- Open-source community & governance documentation: `CONTRIBUTING.md`, `AGENTS.md`, `CODE_OF_CONDUCT.md`, and `SECURITY.md`.
- GitHub configuration: YAML issue forms (`bug_report.yml`, `feature_request.yml`, `new_rule.yml`, `config.yml`), `PULL_REQUEST_TEMPLATE.md`, and `dependabot.yml` (weekly `cargo` and `github-actions` updates).
- Multi-platform GitHub Actions release pipeline (`macos-arm64`, `macos-x86_64`, `linux-arm64`, `linux-x86_64`) with tag/version verification, `SHA256SUMS.txt` checksums, changelog release notes extraction, dry-run `workflow_dispatch`, and optional crates.io publishing when `CARGO_REGISTRY_TOKEN` is configured.

### Changed
- Upgraded `README.md` with brand header, status badges, interactive `valint init` walkthrough & presets table, GitHub Releases installation instructions, library feature-flag docs, and community links.
- Expanded `.github/workflows/ci.yml` to verify `cargo clippy --no-default-features --all-targets -- -D warnings`, `cargo test --no-default-features --lib`, `cargo test --doc`, `cargo doc --no-deps` (with `RUSTDOCFLAGS="-D warnings"`), and `cargo build --examples`.
