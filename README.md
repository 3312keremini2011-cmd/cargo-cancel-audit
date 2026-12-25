# `cargo-cancel-audit`

[![CI](https://github.com/3312keremini2011-cmd/cargo-cancel-audit/actions/workflows/ci.yml/badge.svg)](https://github.com/3312keremini2011-cmd/cargo-cancel-audit/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/3312keremini2011-cmd/cargo-cancel-audit)](https://github.com/3312keremini2011-cmd/cargo-cancel-audit/releases)
[![License: MIT OR Apache-2.0](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](LICENSE-MIT)

Deterministic static analyzer for **Tokio cancellation safety** in Rust. It detects direct and transitive (crate-local `async fn`) cancel-unsafe calls inside `tokio::select!`, `futures::select!` / `select_biased!`, `tokio::try_join!` / `futures::try_join!`, and `tokio::time::timeout` / `timeout_at` using `stable` Rust — no nightly compiler APIs, LLM, GPU, or network calls at runtime.

## Install

### Option 1: One-line installer (Linux / macOS, pre-built binary + SHA-256 check)

```bash
curl -fsSL https://raw.githubusercontent.com/3312keremini2011-cmd/cargo-cancel-audit/main/install.sh | sh
```

### Option 2: `cargo-binstall` (pre-built binary)

```bash
cargo binstall --git https://github.com/3312keremini2011-cmd/cargo-cancel-audit cargo-cancel-audit
```

### Option 3: Build from source via Cargo

```bash
cargo install --git https://github.com/3312keremini2011-cmd/cargo-cancel-audit
```

### Option 4: Download directly

Grab pre-built archives (Linux x86_64, macOS Apple Silicon & Intel, Windows x86_64) and `.sha256` checksums from the [Releases](https://github.com/3312keremini2011-cmd/cargo-cancel-audit/releases) page.

## Usage

Run as a Cargo subcommand or standalone binary:

```bash
# Audit current workspace (human-readable ariadne diagnostics)
cargo cancel-audit

# PR / incremental CI: only report findings in files changed since origin/main
cargo cancel-audit --git-diff origin/main

# Audit a specific crate or file
cargo cancel-audit path/to/crate_or_file.rs

# AI-agent-friendly structured JSON (schema_version: 1, includes `call_chain` for indirect hits)
cargo cancel-audit --format json

# CI / GitHub Code Scanning SARIF v2.1.0
cargo cancel-audit --format sarif > cancel-audit.sarif

# Fail CI on warnings as well as errors
cargo cancel-audit --fail-on warning

# Show one-shot fairness `info` diagnostics and low-confidence matches
cargo cancel-audit --pedantic
cargo cancel-audit --min-severity info

# Control transitive async fn call-graph depth (default: 2; 0 disables call-graph)
cargo cancel-audit --max-depth 3

# Include tests/, benches/, examples/, and #[cfg(test)] modules
cargo cancel-audit --include-tests

# Inspect built-in rules
cargo cancel-audit --list-rules
cargo cancel-audit --explain CA001
```

### Exit Codes

| Code | Meaning |
| :---: | :--- |
| `0` | No findings at or above `--fail-on` threshold (default: `error`) |
| `1` | One or more findings at or above `--fail-on` |
| `2` | CLI, I/O, or configuration error |

## Built-in Rules

| ID | Symbol | Category | Severity |
| :--- | :--- | :--- | :--- |
| `CA001` | `AsyncReadExt::read_exact` | `data-loss` | `error` |
| `CA002` | `AsyncReadExt::read_to_end` | `data-loss` | `error` |
| `CA003` | `AsyncReadExt::read_to_string` | `data-loss` | `error` |
| `CA004` | `AsyncReadExt::read_{u16..f64}{,_le}` | `data-loss` | `error` |
| `CA005` | `AsyncWriteExt::write_all` | `data-loss` | `error` |
| `CA006` | `AsyncWriteExt::write_{u16..f64}{,_le}` | `data-loss` | `error` |
| `CA007` | `AsyncBufReadExt::read_line` | `data-loss` | `error` |
| `CA008` | `tokio::io::{copy, copy_buf, copy_bidirectional, copy_bidirectional_with_sizes}` | `data-loss` | `error` |
| `CA009` | `tokio::sync::mpsc::Sender::{send, send_timeout}` | `data-loss` | `error` |
| `CA010` | `tokio::sync::Barrier::wait` | `data-loss` | `error` |
| `CA101` | `AsyncWriteExt::write_all_buf` | `partial-progress` | `warning` |
| `CA201` | `tokio::sync::Mutex::{lock, lock_owned}` | `fairness` | `warning` (loop) / `info` (one-shot) |
| `CA202` | `tokio::sync::RwLock::{read, write, read_owned, write_owned}` | `fairness` | `warning` (loop) / `info` (one-shot) |
| `CA203` | `tokio::sync::Notify::{notified, notified_owned}` | `fairness` | `warning` (loop) / `info` (one-shot) |
| `CA204` | `tokio::sync::Semaphore::{acquire, acquire_owned, acquire_many, acquire_many_owned}` | `fairness` | `warning` (loop) / `info` (one-shot) |

Cancel-safe operations such as `read`, `read_buf`, `read_u8`, `read_i8`, `read_until`, `write`, `write_buf`, `flush`, `fill_buf`, `next_line`, `mpsc::Receiver::{recv, recv_many}`, `broadcast::Receiver::recv`, `watch::Receiver::changed`, `mpsc::Sender::reserve`, `TcpListener::accept`, `Interval::tick`, and `Child::wait` (when `tokio::sync::Barrier` is not imported) are not flagged.

## Low False-Positive Design

- **Handler separation:** Only the raced future expression (left of `=>`) is audited; the winning handler block (right of `=>`) is allowed to call `write_all`, `read_exact`, etc.
- **Loop-outside `tokio::pin!` tracking:** Borrowing `&mut fut` or `fut.as_mut()` for a future created outside the enclosing loop is recognized as resumable and not flagged.
- **Context-aware fairness severity:** `Mutex::lock`, `RwLock`, `Notify::notified`, and `Semaphore` report `warning` inside looping `select!` constructs and `info` in one-shot races (hidden by default `--min-severity warning`).
- **Arity & import gating:** `RwLock::read()` (0 args) never collides with `AsyncReadExt::read(&mut buf)` (1 arg); `mpsc::Sender::send(msg)` (1 arg) never collides with `reqwest::RequestBuilder::send()` (0 args); `Barrier::wait()` requires `tokio::sync::Barrier` to be imported.
- **Ambiguity-safe call-graph:** Transitive `async fn` resolution skips generic method names (`run`, `read`, `write`, `send`, etc.) across files and refuses to guess when multiple files define the same method name.
- **Crate & test isolation:** Uses `cargo_metadata --no-deps` to isolate non-Tokio crates and skips `tests/`, `benches/`, `examples/`, and external `#[cfg(test)] mod <name>;` files by default.

## Inline & File Suppressions

Use comments (no `rustc` `unknown_lints` warnings):

```rust
// Suppress all rules for the entire file:
// cancel-audit: ignore-file -- legacy generated module

// Or suppress specific rules for the entire file:
// cancel-audit: ignore-file[CA201, CA203]

tokio::select! {
    _ = reader.read_exact(&mut buf) => {} // cancel-audit: ignore
    // cancel-audit: ignore[CA001] -- stream is discarded on cancel
    _ = reader.read_exact(&mut buf) => {}
}
```

## Configuration (`cancel-audit.toml`)

```toml
fail_on = "error"
min_confidence = "medium"
min_severity = "warning"
max_depth = 2
ignore_paths = ["**/generated/**"]
disabled_rules = ["CA201"]

[[extra_rules]]
id = "APP001"
symbol = "MyClient::read_frame"
match_names = ["read_frame"]
call_kind = "method"
arity = [1]
category = "data-loss"
severity = "error"
message = "Custom read_frame is not cancel safe."
suggested_fix = "Pin the future outside the loop with tokio::pin!."
```

## Real-World Verification

Benchmarked on **717 production Rust files** (995 including tests/examples) across five open-source Tokio repositories (`tokio-rs/mini-redis`, `tokio-rs/axum`, `hyperium/tonic`, `hyperium/hyper`, `seanmonstar/reqwest`):

| Repository | Prod Files | Parse Warnings | Errors | Warnings | Notes |
| :--- | :---: | :---: | :---: | :---: | :--- |
| `tokio-rs/mini-redis` | 20 | 0 | 0 | 1 | Genuine loop `CA203` in `src/db.rs:359` |
| `tokio-rs/axum` | 115 | 0 | 0 | 0 | Clean |
| `hyperium/tonic` | 480 | 0 | 1 | 0 | Genuine transitive `CA009` via `run_stream` in `xds-client/src/client/worker.rs:1504` |
| `hyperium/hyper` | 62 | 0 | 0 | 0 | Clean |
| `seanmonstar/reqwest` | 40 | 0 | 0 | 0 | Clean |

## GitHub Actions (SARIF)

```yaml
- name: Run cargo-cancel-audit
  run: cargo cancel-audit --format sarif > cancel-audit.sarif
  continue-on-error: true
- name: Upload SARIF
  uses: github/codeql-action/upload-sarif@v3
  with:
    sarif_file: cancel-audit.sarif
```

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT) at your option.
