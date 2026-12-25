use tokio::io::{AsyncReadExt, AsyncWriteExt};

pub async fn suppression_cases<R, W>(reader: &mut R, writer: &mut W)
where
    R: AsyncReadExt + Unpin,
    W: AsyncWriteExt + Unpin,
{
    let mut buf = [0u8; 32];

    tokio::select! {
        _ = reader.read_exact(&mut buf) => {} // cancel-audit: ignore
        // cancel-audit: ignore[CA001] -- stream discarded on cancel
        _ = reader.read_exact(&mut buf) => {}
        // cancel-audit: ignore[CA201] -- wrong rule id, CA005 must still fire
        _ = writer.write_all(&buf) => {}
        _ = writer.write_all(&buf) => {}
    }
}
