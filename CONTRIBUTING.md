# Contributing to valint

Thank you for your interest in contributing to **valint**! Whether you are fixing a bug, reducing false positives in a Swift rule, adding a new check, or improving documentation, contributions are warmly welcomed.

## Table of Contents

- [Development Setup](#development-setup)
- [Repository Architecture](#repository-architecture)
- [Adding a New Lint Rule](#adding-a-new-lint-rule)
- [Quality Gates](#quality-gates)
- [Commit & PR Guidelines](#commit--pr-guidelines)
- [Code of Conduct](#code-of-conduct)

## Development Setup

### Prerequisites

- **Rust** `1.82` or newer (with `rustfmt` and `clippy` components)
- Optional: **Swift** / **Xcode** / **XcodeGen** when testing rules against real Apple projects

### Clone & Build

```sh
git clone https://github.com/ruivalente99/valint.git
cd valint
cargo build
cargo test
```

Run the CLI directly during development:

```sh
cargo run -- rules
cargo run -- init --yes --root /path/to/swift-project
cargo run -- check --root /path/to/swift-project
```

Run the standalone library example:

```sh
cargo run --example basic_check -- .
```

## Repository Architecture

```text
src/
├── lib.rs          # Crate-root re-exports, ValintEngine, CheckOptions, CheckReport
├── main.rs         # CLI entry point (clap, gated behind the `cli` feature)
├── init.rs         # Interactive `valint init` setup wizard (`cli` feature)
├── config.rs       # .valintconfig schema, discovery, detection, presets, doctor validation
├── diagnostic.rs   # Severity, Category, Diagnostic, RuleMeta, ALL_RULES registry
├── files.rs        # Glob matching, parallel Swift discovery & loading (rayon + walkdir)
├── format.rs       # Output formatters: cli, xcode, json, github, summary
├── lang.rs         # Lightweight language detection heuristics (accent & word checks)
├── lexer.rs        # Single-pass Swift lexer + inline suppression parser
└── checkers/
    ├── mod.rs
    ├── a11y.rs     # Accessibility heuristics
    ├── design.rs   # Design tokens & system color rules
    ├── i18n.rs     # .xcstrings validation & exact-format auto-fixer
    ├── logs.rs     # Logging hygiene & sensitive interpolation checks
    ├── numbers.rs  # Unexplained magic numbers
    ├── spec.rs     # XcodeGen project.yml & PBXResourcesBuildPhase checks
    ├── strings.rs  # Hardcoded UI strings, verbatim literals, comments
    ├── swift.rs    # Swift/SwiftUI safety, concurrency & complexity rules
    └── tests.rs    # Test quality checks
```

Tests and examples:

- `tests/integration.rs` — end-to-end checker, lexer, suppression, and `.xcstrings` fixer tests
- `tests/cli_init.rs` — project detection, preset rendering, and `valint init` CLI tests
- `tests/library_api.rs` — crate-root re-exports, `ValintEngine`, and formatter API tests
- `examples/basic_check.rs` — minimal embedding example for Rust library consumers

> **AI coding agents:** If you are using an AI assistant to contribute, please also point it to [AGENTS.md](AGENTS.md) for invariants and verification commands.

## Adding a New Lint Rule

1. **Choose a category and rule ID**:
   - Use the `<category>/<kebab-case-name>` convention (for example, `swift/implicit-self`).
   - Pick an existing category from `Category` in `src/diagnostic.rs`: `design`, `i18n`, `strings`, `logs`, `swift`, `numbers`, `tests`, `a11y`, or `spec`.

2. **Register rule metadata in `ALL_RULES`**:
   - Add a `RuleMeta` entry to `ALL_RULES` in `src/diagnostic.rs` with the rule ID, `Category`, `default_severity`, and a concise one-line description.
   - `ALL_RULES` is the single source of truth used by `valint rules`, `config::validate_config` (`valint doctor`), and default severity resolution (`rule_default_severity`).

3. **Add configuration fields (if needed)**:
   - Update the matching config struct in `src/config.rs` with sensible `Default` values and `#[serde(default)]` so existing `.valintconfig` files remain backwards-compatible.
   - If the new field accepts regexes, numeric bounds, or file paths, add validation in `validate_config`.

4. **Implement the checker logic**:
   - Add the check in `src/checkers/<category>.rs`.
   - Prefer operating on the pre-lexed `SwiftFile` tokens, comments, and lines from `src/lexer.rs` instead of ad-hoc regex scanning over raw source text.
   - Respect severity overrides via `config.severity_for(rule_id, category)` and skip emission when severity is `Severity::Off`.
   - Respect inline suppressions via `file.suppressions.is_suppressed(line, rule_id, category)`.

5. **Add tests**:
   - Add positive (triggers rule), negative (avoids false positives), and suppression test cases in `tests/integration.rs`.
   - If you changed crate-root APIs or `ALL_RULES` invariants, verify `tests/library_api.rs` passes.

6. **Update documentation**:
   - Add the rule to the Rules Reference table in [README.md](README.md).
   - `CHANGELOG.md` is updated automatically by `release-please` from your Conventional Commit message.

## Quality Gates

Every pull request must pass all of the following checks locally (and in CI):

```sh
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
cargo test --no-default-features --lib
cargo test --doc
RUSTDOCFLAGS="-D warnings" cargo doc --no-deps
cargo build --examples
```

If formatting fails, run `cargo fmt` and re-check.

## Commit & PR Guidelines

### Conventional Commits

We follow [Conventional Commits](https://www.conventionalcommits.org/):

- `feat(<scope>): ...` — new rules, CLI features, or library APIs
- `fix(<scope>): ...` — bug fixes or false-positive reductions
- `docs(<scope>): ...` — documentation, rustdocs, or README updates
- `refactor(<scope>): ...` — internal restructuring with no behavior change
- `test(<scope>): ...` — test additions or updates
- `chore(<scope>): ...` — tooling, CI, or dependency maintenance

### Automated Releases

Releases are automated via **release-please** (configured in `release-please-config.json` and `.release-please-manifest.json`):

- Every push to `main` runs `release-please`, which opens/updates a Release PR with the next SemVer version bump, updated `Cargo.toml`/`Cargo.lock` (plus marked snippets in `README.md` and `src/lib.rs`), and an auto-generated `CHANGELOG.md`.
- Bump rules while `< 1.0.0` (`bump-minor-pre-major: true`): `fix:` / `perf:` bump **patch**, `feat:` / `feat!:` bump **minor**. Use a `Release-As: X.Y.Z` commit footer to force a specific version (e.g. `1.0.0`).
- Merging the Release PR automatically creates the `vX.Y.Z` tag and GitHub Release, compiles prebuilt binaries for all 4 platforms with `SHA256SUMS.txt`, uploads them to the release, and publishes to crates.io when `CARGO_REGISTRY_TOKEN` is configured.

### Pull Request Checklist

- [ ] Code builds cleanly with and without the default `cli` feature
- [ ] All quality gates pass (`fmt`, `clippy`, `test`, `--no-default-features --lib`, `test --doc`, `doc --no-deps`, `build --examples`)
- [ ] New or changed rules include positive, negative, and suppression tests
- [ ] False-positive risks are considered and documented
- [ ] `README.md` is updated for user-facing changes (and commit messages follow Conventional Commits for automated `CHANGELOG.md` generation)
- [ ] Changes stay focused and follow existing repository conventions

## Code of Conduct

Participation in this project is governed by our [Code of Conduct](CODE_OF_CONDUCT.md). Please read it before contributing.

If you believe you have found a security vulnerability, do **not** open a public issue — see [SECURITY.md](SECURITY.md) instead.
