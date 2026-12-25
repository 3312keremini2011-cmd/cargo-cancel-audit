use crate::model::{CallKind, MethodSignature, RuleCategory, RuleEntry, Severity};

fn multi_byte_int_suffixes() -> &'static [&'static str] {
    &[
        "u16", "i16", "u32", "i32", "u64", "i64", "u128", "i128", "f32", "f64",
    ]
}

fn int_method_signatures(prefix: &str, arity: usize) -> Vec<MethodSignature> {
    let mut sigs = Vec::new();
    for suffix in multi_byte_int_suffixes() {
        sigs.push(MethodSignature::new(format!("{prefix}_{suffix}"), arity));
        sigs.push(MethodSignature::new(format!("{prefix}_{suffix}_le"), arity));
    }
    sigs
}

pub fn builtin_rules() -> Vec<RuleEntry> {
    vec![
        RuleEntry {
            id: "CA001".to_string(),
            symbol: "AsyncReadExt::read_exact".to_string(),
            signatures: vec![MethodSignature::new("read_exact", 1)],
            call_kind: CallKind::Method,
            category: RuleCategory::DataLoss,
            default_severity: Severity::Error,
            message: "`read_exact` is not cancel safe: if cancelled before the buffer is full, bytes already read may be lost or left partially filled.".to_string(),
            suggested_fix: "Use `read` or `read_buf` with a persistent buffer across loop iterations, pin the future outside the loop with `tokio::pin!`, or use `tokio_util::codec::FramedRead`.".to_string(),
            doc_url: "https://docs.rs/tokio/latest/tokio/io/trait.AsyncReadExt.html#method.read_exact".to_string(),
        },
        RuleEntry {
            id: "CA002".to_string(),
            symbol: "AsyncReadExt::read_to_end".to_string(),
            signatures: vec![MethodSignature::new("read_to_end", 1)],
            call_kind: CallKind::Method,
            category: RuleCategory::DataLoss,
            default_severity: Severity::Error,
            message: "`read_to_end` is not cancel safe: if cancelled before EOF, already-read bytes can leave the stream and buffer out of sync.".to_string(),
            suggested_fix: "Loop with `read` or `read_buf` into a persistent `Vec<u8>`, or pin the future outside the loop with `tokio::pin!`.".to_string(),
            doc_url: "https://docs.rs/tokio/latest/tokio/io/trait.AsyncReadExt.html#method.read_to_end".to_string(),
        },
        RuleEntry {
            id: "CA003".to_string(),
            symbol: "AsyncReadExt::read_to_string".to_string(),
            signatures: vec![MethodSignature::new("read_to_string", 1)],
            call_kind: CallKind::Method,
            category: RuleCategory::DataLoss,
            default_severity: Severity::Error,
            message: "`read_to_string` is not cancel safe: cancellation can drop partially read bytes and corrupt UTF-8 decoding guarantees.".to_string(),
            suggested_fix: "Accumulate bytes with `read_buf` into a persistent `Vec<u8>` and validate UTF-8 after completion.".to_string(),
            doc_url: "https://docs.rs/tokio/latest/tokio/io/trait.AsyncReadExt.html#method.read_to_string".to_string(),
        },
        RuleEntry {
            id: "CA004".to_string(),
            symbol: "AsyncReadExt::read_{u16..f64}{,_le}".to_string(),
            signatures: int_method_signatures("read", 0),
            call_kind: CallKind::Method,
            category: RuleCategory::DataLoss,
            default_severity: Severity::Error,
            message: "Multi-byte numeric `read_*` helpers are not cancel safe: partial bytes read before cancellation are discarded.".to_string(),
            suggested_fix: "Use `read_buf` with a persistent buffer and `bytes::Buf` (or `FramedRead`). Note: single-byte `read_u8`/`read_i8` are cancel safe.".to_string(),
            doc_url: "https://docs.rs/tokio/latest/tokio/io/trait.AsyncReadExt.html#method.read_u32".to_string(),
        },
        RuleEntry {
            id: "CA005".to_string(),
            symbol: "AsyncWriteExt::write_all".to_string(),
            signatures: vec![MethodSignature::new("write_all", 1)],
            call_kind: CallKind::Method,
            category: RuleCategory::DataLoss,
            default_severity: Severity::Error,
            message: "`write_all` is not cancel safe: some bytes may already have been written before cancellation, and retrying writes from the start duplicates data.".to_string(),
            suggested_fix: "Use `write` or `write_buf` while tracking written progress, or `write_all_buf` with a `bytes::Buf` cursor (or pin the future outside the loop).".to_string(),
            doc_url: "https://docs.rs/tokio/latest/tokio/io/trait.AsyncWriteExt.html#method.write_all".to_string(),
        },
        RuleEntry {
            id: "CA006".to_string(),
            symbol: "AsyncWriteExt::write_{u16..f64}{,_le}".to_string(),
            signatures: int_method_signatures("write", 1),
            call_kind: CallKind::Method,
            category: RuleCategory::DataLoss,
            default_severity: Severity::Error,
            message: "Multi-byte numeric `write_*` helpers are not cancel safe: partial bytes may be written before cancellation.".to_string(),
            suggested_fix: "Encode the value into a byte buffer first and write it with `write_buf` or a pinned future.".to_string(),
            doc_url: "https://docs.rs/tokio/latest/tokio/io/trait.AsyncWriteExt.html#method.write_u32".to_string(),
        },
        RuleEntry {
            id: "CA007".to_string(),
            symbol: "AsyncBufReadExt::read_line".to_string(),
            signatures: vec![MethodSignature::new("read_line", 1)],
            call_kind: CallKind::Method,
            category: RuleCategory::DataLoss,
            default_severity: Severity::Error,
            message: "`read_line` is not cancel safe: if cancelled mid-line, partial data may be lost and the buffer contents are unspecified.".to_string(),
            suggested_fix: "Use `Lines::next_line`, `read_until` with manual UTF-8 validation, or `tokio_util::codec::LinesCodec`.".to_string(),
            doc_url: "https://docs.rs/tokio/latest/tokio/io/trait.AsyncBufReadExt.html#method.read_line".to_string(),
        },
        RuleEntry {
            id: "CA008".to_string(),
            symbol: "tokio::io::{copy, copy_buf, copy_bidirectional}".to_string(),
            signatures: vec![
                MethodSignature::new("copy", 2),
                MethodSignature::new("copy_buf", 2),
                MethodSignature::new("copy_bidirectional", 2),
            ],
            call_kind: CallKind::FreeFn,
            category: RuleCategory::DataLoss,
            default_severity: Severity::Error,
            message: "`tokio::io::copy*` is not cancel safe: an arbitrary number of bytes may already be copied and internal buffered state is lost on drop.".to_string(),
            suggested_fix: "Do not reuse the streams after cancellation, or pin the copy future outside the `select!` loop with `tokio::pin!`.".to_string(),
            doc_url: "https://docs.rs/tokio/latest/tokio/io/fn.copy.html".to_string(),
        },
        RuleEntry {
            id: "CA009".to_string(),
            symbol: "tokio::sync::mpsc::Sender::send".to_string(),
            signatures: vec![MethodSignature::new("send", 1)],
            call_kind: CallKind::Method,
            category: RuleCategory::DataLoss,
            default_severity: Severity::Error,
            message: "`mpsc::Sender::send` drops the message if cancelled while waiting for channel capacity and loses queue position.".to_string(),
            suggested_fix: "Wait for `sender.reserve()` inside `select!` and then call `permit.send(msg)` synchronously in the branch handler.".to_string(),
            doc_url: "https://docs.rs/tokio/latest/tokio/sync/mpsc/struct.Sender.html#method.send".to_string(),
        },
        RuleEntry {
            id: "CA101".to_string(),
            symbol: "AsyncWriteExt::write_all_buf".to_string(),
            signatures: vec![MethodSignature::new("write_all_buf", 1)],
            call_kind: CallKind::Method,
            category: RuleCategory::PartialProgress,
            default_severity: Severity::Warning,
            message: "`write_all_buf` may write a partial prefix before cancellation, though it advances the buffer by the number of bytes written.".to_string(),
            suggested_fix: "Verify that partial writes are safe for your protocol and continue draining the same `Buf` on retry.".to_string(),
            doc_url: "https://docs.rs/tokio/latest/tokio/io/trait.AsyncWriteExt.html#method.write_all_buf".to_string(),
        },
        RuleEntry {
            id: "CA201".to_string(),
            symbol: "tokio::sync::Mutex::{lock, lock_owned}".to_string(),
            signatures: vec![
                MethodSignature::new("lock", 0),
                MethodSignature::new("lock_owned", 0),
            ],
            call_kind: CallKind::Method,
            category: RuleCategory::Fairness,
            default_severity: Severity::Warning,
            message: "Cancelling `Mutex::lock` does not lose data, but it forfeits the caller's place in the FIFO waiter queue (starvation risk).".to_string(),
            suggested_fix: "If fairness matters, pin the lock future outside the loop with `tokio::pin!`.".to_string(),
            doc_url: "https://docs.rs/tokio/latest/tokio/sync/struct.Mutex.html#method.lock".to_string(),
        },
        RuleEntry {
            id: "CA202".to_string(),
            symbol: "tokio::sync::RwLock::{read, write, read_owned, write_owned}".to_string(),
            signatures: vec![
                MethodSignature::new("read", 0),
                MethodSignature::new("write", 0),
                MethodSignature::new("read_owned", 0),
                MethodSignature::new("write_owned", 0),
            ],
            call_kind: CallKind::Method,
            category: RuleCategory::Fairness,
            default_severity: Severity::Warning,
            message: "Cancelling `RwLock::{read,write}` does not lose data, but it forfeits the caller's place in the waiter queue (starvation risk).".to_string(),
            suggested_fix: "If fairness matters, pin the guard future outside the loop with `tokio::pin!`.".to_string(),
            doc_url: "https://docs.rs/tokio/latest/tokio/sync/struct.RwLock.html#method.read".to_string(),
        },
        RuleEntry {
            id: "CA203".to_string(),
            symbol: "tokio::sync::Notify::{notified, notified_owned}".to_string(),
            signatures: vec![
                MethodSignature::new("notified", 0),
                MethodSignature::new("notified_owned", 0),
            ],
            call_kind: CallKind::Method,
            category: RuleCategory::Fairness,
            default_severity: Severity::Warning,
            message: "Recreating `Notify::notified()` on each `select!` iteration forfeits queue position and can miss notifications.".to_string(),
            suggested_fix: "Pin the `notified()` future outside the loop with `tokio::pin!` and call `.enable()` if you need to register before checking state.".to_string(),
            doc_url: "https://docs.rs/tokio/latest/tokio/sync/struct.Notify.html#method.notified".to_string(),
        },
        RuleEntry {
            id: "CA204".to_string(),
            symbol: "tokio::sync::Semaphore::{acquire, acquire_owned, acquire_many, acquire_many_owned}".to_string(),
            signatures: vec![
                MethodSignature::new("acquire", 0),
                MethodSignature::new("acquire_owned", 0),
                MethodSignature::new("acquire_many", 1),
                MethodSignature::new("acquire_many_owned", 1),
            ],
            call_kind: CallKind::Method,
            category: RuleCategory::Fairness,
            default_severity: Severity::Warning,
            message: "Cancelling `Semaphore::acquire*` forfeits the caller's place in the FIFO waiter queue (starvation risk).".to_string(),
            suggested_fix: "If fairness matters, pin the acquire future outside the loop with `tokio::pin!`.".to_string(),
            doc_url: "https://docs.rs/tokio/latest/tokio/sync/struct.Semaphore.html#method.acquire".to_string(),
        },
    ]
}
