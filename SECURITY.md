# Security Policy

## Supported Versions

Security fixes are released for the latest minor version on the active branch:

| Version | Supported |
| --- | --- |
| `0.1.x` | :white_check_mark: |
| `< 0.1.0` | :x: |

## Reporting a Vulnerability

Please **do not** report security vulnerabilities through public GitHub issues, pull requests, or discussions.

Report vulnerabilities privately using GitHub Security Advisories:

- <https://github.com/ruivalente99/valint/security/advisories/new>

When submitting a report, please include:

- The affected `valint` version (or commit hash)
- A clear description of the vulnerability and potential impact
- Minimal reproduction steps (sample `.valintconfig`, Swift file, or `.xcstrings` input if applicable)
- Any suggested remediation, if known

## Scope

Relevant security areas for `valint` include:

- Arbitrary file reads/writes outside the intended project root (e.g., via `.valintconfig` paths or `valint fix`)
- Command injection or unsafe external process execution (e.g., in `spec` / `xcodegen dump`)
- Denial of service / catastrophic backtracking (ReDoS) or panics on untrusted Swift, TOML, or `.xcstrings` inputs
- Supply-chain or release artifact integrity issues in GitHub Actions workflows

Note that intentional diagnostic output or false positives/negatives in lint rules are generally bugs rather than security vulnerabilities — please use the regular issue tracker for those.

## Response Expectations

- **Initial acknowledgment:** within 3 business days
- **Triage & assessment:** within 7 business days
- **Fix & advisory:** coordinated privately as soon as a patch is validated, with credit given to the reporter unless anonymity is requested

Thank you for helping keep `valint` and its users safe.
