use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, Barrier, Mutex, Notify, RwLock, Semaphore};

pub async fn trigger_all_rules<R, W, B>(
    reader: &mut R,
    writer: &mut W,
    buf_reader: &mut B,
    tx: &mpsc::Sender<String>,
    mutex: &Mutex<i32>,
    rwlock: &RwLock<i32>,
    notify: &Notify,
    semaphore: &Semaphore,
    barrier: &Barrier,
    mut rx: mpsc::Receiver<i32>,
) where
    R: AsyncReadExt + Unpin,
    W: AsyncWriteExt + Unpin,
    B: AsyncBufReadExt + Unpin,
{
    let mut buf = [0u8; 64];
    let mut vec = Vec::new();
    let mut text = String::new();
    let mut cursor = std::io::Cursor::new(vec![]);

    loop {
        tokio::select! {
            _ = reader.read_exact(&mut buf) => {}
            _ = reader.read_to_end(&mut vec) => {}
            _ = reader.read_to_string(&mut text) => {}
            _ = reader.read_u32() => {}
            _ = writer.write_all(&buf) => {}
            _ = writer.write_u64_le(42) => {}
            _ = buf_reader.read_line(&mut text) => {}
            _ = tokio::io::copy(reader, writer) => {}
            _ = tx.send("hello".to_string()) => {}
            _ = writer.write_all_buf(&mut cursor) => {}
            _ = mutex.lock() => {}
            _ = rwlock.read() => {}
            _ = notify.notified() => {}
            _ = semaphore.acquire() => {}
            _ = rx.recv() => break,
        }
    }

    let local_fut = reader.read_exact(&mut buf);
    tokio::select! {
        _ = local_fut => {}
        _ = async move {
            reader.read_exact(&mut buf).await.ok();
        } => {}
        _ = writer.write_all(&buf).fuse() => {}
        _ = rx.recv() => {}
    }

    let _ = tokio::time::timeout(Duration::from_secs(5), reader.read_exact(&mut buf)).await;
    let _ = tokio::try_join!(reader.read_exact(&mut buf), barrier.wait());
    let _ = tx.send_timeout("hi".to_string(), Duration::from_secs(1));
    futures::select! {
        _ = reader.read_exact(&mut buf).fuse() => {}
        _ = tx.send_timeout("x".to_string(), Duration::from_secs(1)).fuse() => {}
        complete => {}
    }
    futures::select_biased! {
        _ = tokio::io::copy_bidirectional_with_sizes(reader, writer, 1024, 1024).fuse() => {}
        default => {}
    }
}
