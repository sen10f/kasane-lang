pub fn count_lines(path: &str) -> std::io::Result<u32> {
    let buf = std::fs::read(path)?;
    let mut n = buf.iter().filter(|&&b| b == 10).count() as u32;
    if buf.last().is_some_and(|&b| b != 10) {
        n += 1;
    }
    Ok(n)
}
