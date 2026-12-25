# Contributing to `cargo-cancel-audit`

Thank you for helping improve cancellation safety analysis for Rust and Tokio!

## Development Setup

```bash
git clone https://github.com/3312keremini2011-cmd/cargo-cancel-audit
cd cargo-cancel-audit
cargo test --all-targets
cargo clippy --all-targets -- -D warnings
cargo fmt --all -- --check
```

## Adding or Adjusting a Rule

1. Verify the method's cancellation safety directly against official `docs.rs/tokio` documentation.
2. Add or update the rule in `src/rules/catalog.rs` with the exact `(method_name, arity)` signature and official `doc_url`.
3. Add positive coverage to `tests/fixtures/true_positives.rs` and any collision / cancel-safe coverage to `tests/fixtures/true_negatives.rs`.
4. Prefer **zero false positives** over aggressive heuristics: gate ambiguous names (like `Barrier::wait`) on imports or arity.

## Pull Requests

- Keep changes focused and small.
- Run `cargo fmt --all -- --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test --all-targets` before opening a PR.
- Include a brief note explaining real-world impact or regression coverage when modifying rules or the analyzer.
