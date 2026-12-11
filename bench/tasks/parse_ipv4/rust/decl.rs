#[derive(Debug, PartialEq)]
pub enum IpErr { WrongPartCount, BadOctet, OutOfRange }
pub fn parse_ipv4(text: &str) -> Result<u32, IpErr>
