use std::io::Write;

pub fn sync_write(w: &mut impl Write) {
    let _ = w.write_all(b"hello");
}
