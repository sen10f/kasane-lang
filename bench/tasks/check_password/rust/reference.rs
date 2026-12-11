#[derive(Debug, PartialEq)]
pub enum PwErr {
    TooShort,
    NoDigit,
    NoUpper,
}

pub fn check_password(pw: &str) -> Result<(), PwErr> {
    if pw.len() < 8 {
        return Err(PwErr::TooShort);
    }
    if !pw.bytes().any(|c| c.is_ascii_digit()) {
        return Err(PwErr::NoDigit);
    }
    if !pw.bytes().any(|c| c.is_ascii_uppercase()) {
        return Err(PwErr::NoUpper);
    }
    Ok(())
}
