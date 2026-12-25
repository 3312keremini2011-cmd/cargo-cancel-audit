use std::io::BufRead;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::{broadcast, mpsc, oneshot, watch};
use tokio::time::Interval;

pub async fn safe_patterns<R, W, B>(
    reader: &mut R,
    writer: &mut W,
    buf_reader: &mut B,
    listener: &TcpListener,
    interval: &mut Interval,
    tx: &mpsc::Sender<u32>,
    unbounded_tx: &mpsc::UnboundedSender<u32>,
    mpsc_rx: &mut mpsc::Receiver<u32>,
    bcast_rx: &mut broadcast::Receiver<u32>,
    watch_rx: &mut watch::Receiver<u32>,
    mut oneshot_rx: oneshot::Receiver<u32>,
) where
    R: AsyncReadExt + Unpin,
    W: AsyncWriteExt + Unpin,
    B: AsyncBufReadExt + Unpin,
{
    let mut buf = [0u8; 64];
    let mut vec = Vec::new();
    let mut batch = Vec::new();
    let mut lines = buf_reader.lines();

    // 1. Safe cancel-safe methods
    tokio::select! {
        _ = reader.read(&mut buf) => {
            // Handler RHS is NOT raced: write_all here MUST NOT be flagged.
            writer.write_all(&buf).await.ok();
        }
        _ = reader.read_buf(&mut vec) => {}
        _ = reader.read_u8() => {}
        _ = reader.read_i8() => {}
        _ = buf_reader.read_until(b'\n', &mut vec) => {}
        _ = writer.write(&buf) => {}
        _ = writer.write_buf(&mut &buf[..]) => {}
        _ = buf_reader.fill_buf() => {}
        _ = lines.next_line() => {}
        _ = mpsc_rx.recv() => {}
        _ = mpsc_rx.recv_many(&mut batch, 8) => {}
        _ = bcast_rx.recv() => {}
        _ = watch_rx.changed() => {}
        _ = &mut oneshot_rx => {}
        _ = tx.reserve() => {}
        _ = unbounded_tx.closed() => {}
        _ = listener.accept() => {}
        _ = interval.tick() => {}
        _ = writer.flush() => {}
        _ = child.wait() => {}
        _ = client.get("https://example.com").send() => {}
    }

    // 2. Official Tokio safe pattern: pin outside loop, borrow &mut fut / as_mut() inside loop
    let pinned_read = reader.read_exact(&mut buf);
    tokio::pin!(pinned_read);
    tokio::pin! {
        let pinned_write = writer.write_all(&buf);
    }
    loop {
        tokio::select! {
            _ = &mut pinned_read => break,
            _ = pinned_write.as_mut() => break,
            _ = interval.tick() => {}
        }
    }
}

// 3. Sync std::io in non-async function
pub fn sync_std_io(reader: &mut impl BufRead) {
    let mut s = String::new();
    let _ = reader.read_line(&mut s);
}

// 4. Custom unrelated macro
pub fn custom_macro() {
    my_macro! {
        _ = reader.read_exact(&mut buf) => {}
    }
}
