#[derive(Debug, PartialEq)]
pub enum ParseErr {
    Empty,
    InvalidDigit,
    Overflow,
}

pub fn parse_i32(text: &str) -> Result<i32, ParseErr> {
    let bytes = text.as_bytes();
    let (neg, digits) = match bytes.first() {
        Some(b'-') => (true, &bytes[1..]),
        Some(b'+') => (false, &bytes[1..]),
        Some(_) => (false, bytes),
        None => return Err(ParseErr::Empty),
    };
    if digits.is_empty() {
        return Err(ParseErr::Empty);
    }
    let mut acc: i64 = 0;
    for &c in digits {
        if !c.is_ascii_digit() {
            return Err(ParseErr::InvalidDigit);
        }
        if acc <= 2_147_483_648 {
            acc = acc * 10 + (c - b'0') as i64;
        }
    }
    let v = if neg { -acc } else { acc };
    i32::try_from(v).map_err(|_| ParseErr::Overflow)
}
