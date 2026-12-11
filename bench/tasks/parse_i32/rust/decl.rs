#[derive(Debug, PartialEq)]
pub enum ParseErr { Empty, InvalidDigit, Overflow }
pub fn parse_i32(text: &str) -> Result<i32, ParseErr>
