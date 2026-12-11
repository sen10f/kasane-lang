pub fn is_identifier(s: &str) -> bool {
    let mut it = s.bytes();
    match it.next() {
        Some(c) if c.is_ascii_alphabetic() || c == b'_' => it.all(|c| c.is_ascii_alphanumeric() || c == b'_'),
        _ => false,
    }
}
