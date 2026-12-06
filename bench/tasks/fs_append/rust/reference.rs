use std::io::{Read, Write};

pub fn append_and_size(path: &str, text: &str) -> std::io::Result<usize> {
    let mut f = std::fs::OpenOptions::new().append(true).create(true).open(path)?;
    f.write_all(text.as_bytes())?;
    drop(f);
    let mut buf = Vec::new();
    std::fs::File::open(path)?.read_to_end(&mut buf)?;
    Ok(buf.len())
}
