#[derive(Debug, PartialEq)]
pub enum RangeErr { NoDash, BadNumber, Reversed }
pub fn parse_range_len(text: &str) -> Result<u32, RangeErr>
