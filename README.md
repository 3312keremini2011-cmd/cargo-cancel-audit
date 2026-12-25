# `cargo-cancel-audit`

Deterministic static analyzer for **Tokio cancellation safety** in Rust. It catches cancel-unsafe calls inside `tokio::select!`, `tokio::time::timeout`, and `tokio::time::timeout_at` using `stable` Rust — no nightly compiler APIs, LLM, GPU, or network calls at runtime.

## Install

```bash
cargo install --path .
```

## Usage

Run as a Cargo subcommand or standalone binary:

```bash
# Audit current workspace (human-readable ariadne diagnostics)
cargo cancel-audit

# Audit a specific crate or file
cargo cancel-audit path/to/crate_or_file.rs

# AI-agent-friendly structured JSON (schema_version: 1)
cargo cancel-audit --format json

# CI / GitHub Code Scanning SARIF v2.1.0
cargo cancel-audit --format sarif > cancel-audit.sarif

# Fail CI on warnings as well as errors
cargo cancel-audit --fail-on warning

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
| `CA008` | `tokio::io::{copy, copy_buf, copy_bidirectional}` | `data-loss` | `error` |
| `CA009` | `tokio::sync::mpsc::Sender::send` | `data-loss` | `error` |
| `CA101` | `AsyncWriteExt::write_all_buf` | `partial-progress` | `warning` |
| `CA201` | `tokio::sync::Mutex::{lock, lock_owned}` | `fairness` | `warning` |
| `CA202` | `tokio::sync::RwLock::{read, write, read_owned, write_owned}` | `fairness` | `warning` |
| `CA203` | `tokio::sync::Notify::{notified, notified_owned}` | `fairness` | `warning` |
| `CA204` | `tokio::sync::Semaphore::{acquire, acquire_owned, acquire_many, acquire_many_owned}` | `fairness` | `warning` |

Cancel-safe operations such as `read`, `read_buf`, `read_u8`, `read_i8`, `read_until`, `write`, `write_buf`, `fill_buf`, `next_line`, `mpsc::Receiver::{recv, recv_many}`, `broadcast::Receiver::recv`, `watch::Receiver::changed`, `mpsc::Sender::reserve`, `TcpListener::accept`, and `Interval::tick` are never flagged.

## Low False-Positive Design

- **Handler separation:** Only the raced future expression (left of `=>`) is audited; the winning handler block (right of `=>`) is allowed to call `write_all`, `read_exact`, etc.
- **Loop-outside `tokio::pin!` tracking:** Borrowing `&mut fut` or `fut.as_mut()` for a future created outside the enclosing loop is recognized as resumable and not flagged.
- **Arity matching:** `RwLock::read()` (0 args) never collides with `AsyncReadExt::read(&mut buf)` (1 arg), and `mpsc::Sender::send(msg)` (1 arg) never collides with `reqwest::RequestBuilder::send()` (0 args).
- **Crate isolation:** Uses `cargo_metadata --no-deps` so non-Tokio crates are filtered by default (`--min-confidence medium`).

## Inline Suppressions

Use comments (no `rustc` `unknown_lints` warnings):

```rust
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
