#[derive(Debug, PartialEq)]
pub enum KvErr {
    MissingEquals,
    EmptyKey,
    BadValue,
}

fn digits_value(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

pub fn parse_kv_sum(text: &str) -> Result<u32, KvErr> {
    if text.is_empty() {
        return Ok(0);
    }
    let mut total: u32 = 0;
    for pair in text.split(';') {
        let (key, value) = pair.split_once('=').ok_or(KvErr::MissingEquals)?;
        if key.is_empty() {
            return Err(KvErr::EmptyKey);
        }
        let v = digits_value(value).ok_or(KvErr::BadValue)?;
        total = total.checked_add(v).ok_or(KvErr::BadValue)?;
    }
    Ok(total)
}
