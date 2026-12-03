#[derive(Debug, PartialEq)]
pub enum ParseError {
    Empty,
    BadChar(u8),
}

pub fn digit_sum(text: &str) -> Result<u32, ParseError> {
    if text.is_empty() {
        return Err(ParseError::Empty);
    }
    let mut s = 0;
    for b in text.bytes() {
        if !b.is_ascii_digit() {
            return Err(ParseError::BadChar(b));
        }
        s += (b - b'0') as u32;
    }
    Ok(s)
}

pub fn double_digit_sum(text: &str) -> Result<u32, ParseError> {
    let s = digit_sum(text)?;
    Ok(s * 2)
}
