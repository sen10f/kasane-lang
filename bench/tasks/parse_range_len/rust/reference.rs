#[derive(Debug, PartialEq)]
pub enum RangeErr {
    NoDash,
    BadNumber,
    Reversed,
}

fn digits_value(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

pub fn parse_range_len(text: &str) -> Result<u32, RangeErr> {
    let (a, b) = text.split_once('-').ok_or(RangeErr::NoDash)?;
    let x = digits_value(a).ok_or(RangeErr::BadNumber)?;
    let y = digits_value(b).ok_or(RangeErr::BadNumber)?;
    if x > y {
        return Err(RangeErr::Reversed);
    }
    Ok(y - x + 1)
}
