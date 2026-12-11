#[derive(Debug, PartialEq)]
pub enum PwErr { TooShort, NoDigit, NoUpper }
pub fn check_password(pw: &str) -> Result<(), PwErr>
