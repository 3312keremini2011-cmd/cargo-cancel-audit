use tokio::io::AsyncReadExt;

pub async fn unsafe_read<R: AsyncReadExt + Unpin>(reader: &mut R) {
    let mut buf = [0u8; 16];
    tokio::select! {
        _ = reader.read_exact(&mut buf) => {}
    }
}
