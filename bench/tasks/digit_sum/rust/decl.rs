#[derive(Debug, PartialEq)]
pub enum ParseError {
    Empty,
    BadChar(u8),
}
pub fn digit_sum(text: &str) -> Result<u32, ParseError>
pub fn double_digit_sum(text: &str) -> Result<u32, ParseError>
