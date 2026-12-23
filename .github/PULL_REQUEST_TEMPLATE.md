## Summary

<!-- Briefly describe what this PR changes and why. -->

## Type of change

- [ ] Bug fix (false positive / false negative / crash)
- [ ] New lint rule
- [ ] Feature (CLI, init wizard, config, formatter, library API)
- [ ] Documentation / governance
- [ ] Refactor / chore / CI

## Related issue

<!-- e.g., Fixes #123 -->

## Checklist

- [ ] `cargo fmt --check` passes
- [ ] `cargo clippy --all-targets -- -D warnings` passes
- [ ] `cargo test` passes
- [ ] `cargo test --no-default-features --lib` passes
- [ ] `cargo test --doc` passes
- [ ] `RUSTDOCFLAGS="-D warnings" cargo doc --no-deps` passes
- [ ] `cargo build --examples` passes
- [ ] Added/updated tests (positive, negative, and suppression cases for rule changes)
- [ ] Updated `README.md` and `CHANGELOG.md` (if user-facing)
