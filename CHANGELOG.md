# Changelog

All notable changes to this project will be documented in this file.

## [0.3.1] - 2026-12-25

### Fixed
- Unified both macOS release targets (`aarch64-apple-darwin` and `x86_64-apple-darwin`) onto a single `macos-latest` runner in `.github/workflows/release.yml` to avoid GitHub runner queue cancellations.

## [0.3.0] - 2026-12-25

### Added
- `--git-diff <REF>` flag to report findings only in `.rs` files changed relative to a git ref (plus untracked `.rs` files) while keeping full crate visibility for transitive call-graph resolution.
- File-level suppression directives: `// cancel-audit: ignore-file` and `// cancel-audit: ignore-file[CA001, CA201]`.
- `[package.metadata.binstall]` metadata for fast pre-built installs via `cargo binstall cargo-cancel-audit`.
- `install.sh` one-line installer with SHA-256 checksum verification for Linux and macOS.
- Cross-platform GitHub Actions CI matrix (`ubuntu-latest`, `macos-latest`, `windows-latest`) and multi-target release workflow (`x86_64-unknown-linux-gnu`, `aarch64-apple-darwin`, `x86_64-apple-darwin`, `x86_64-pc-windows-msvc`) with `.sha256` checksums.
- Community templates: `CONTRIBUTING.md`, bug report and feature request issue templates.

## [0.2.0] - 2026-12-25

### Added
- Crate-local transitive `async fn` call-graph analysis (`--max-depth`, default `2`, `0` to disable) with `call_chain` reporting in human, JSON, and SARIF outputs.
- Ambiguity-safe call resolution: refuses to guess across conflicting multi-file definitions or generic method names (`read`, `write`, `send`, `run`, `handle`, etc.).
- Support for `tokio::try_join!`, `futures::try_join!`, `futures::select!`, and `futures::select_biased!` macros.
- New verified rules and signatures:
  - `CA010`: `tokio::sync::Barrier::wait` (confidence-gated on `tokio::sync::Barrier` import so cancel-safe `Child::wait()` never false-positives).
  - `CA009`: added `tokio::sync::mpsc::Sender::send_timeout`.
  - `CA008`: added `tokio::io::copy_bidirectional_with_sizes`.
- `--min-severity` and `--pedantic` CLI flags (plus `min_severity` and `max_depth` in `cancel-audit.toml`).
- Automatic skipping of Cargo `tests/`, `benches/`, `examples/` directories and external `#[cfg(test)] mod <name>;` files when `--include-tests` is not set.
- Dual licensing (`LICENSE-MIT`, `LICENSE-APACHE`) and GitHub Actions CI/release workflows.
- Expanded integration and stress test suite (57 total tests).

### Changed
- Context-aware fairness severity: `CA201`–`CA204` report `warning` inside looping `select!` constructs and `info` in one-shot `select!`, `timeout`, or `try_join!` contexts (hidden by default `--min-severity warning`, visible with `--min-severity info` or `--pedantic`).

## [0.1.0] - 2026-12-25

### Added
- Initial stable-Rust static analyzer for Tokio cancellation safety in `tokio::select!` and `tokio::time::timeout{,_at}`.
- Verified rules `CA001`–`CA009`, `CA101`, and `CA201`–`CA204` with strict arity matching and cancel-safe allowlist.
- Dedicated `syn` parser for `tokio::select!`, loop-outside `tokio::pin!` / `&mut fut` tracking, and inline `// cancel-audit: ignore` suppressions.
- `human` (`ariadne`), `json` (`schema_version: 1`), and `sarif` (v2.1.0) reporters.
- `cargo_metadata --no-deps` workspace discovery and `cancel-audit.toml` configuration.
