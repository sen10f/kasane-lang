pub fn parse_hex(text: &str) -> Option<u32> {
    let body = text
        .strip_prefix("0x")
        .or_else(|| text.strip_prefix("0X"))
        .unwrap_or(text);
    if body.is_empty() {
        return None;
    }
    let mut acc: u32 = 0;
    for c in body.chars() {
        let d = c.to_digit(16)?;
        acc = acc.checked_mul(16)?.checked_add(d)?;
    }
    Some(acc)
}
