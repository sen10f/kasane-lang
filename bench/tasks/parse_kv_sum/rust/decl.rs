#[derive(Debug, PartialEq)]
pub enum KvErr { MissingEquals, EmptyKey, BadValue }
pub fn parse_kv_sum(text: &str) -> Result<u32, KvErr>
