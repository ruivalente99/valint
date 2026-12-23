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
