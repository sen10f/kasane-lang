#[derive(Debug, PartialEq)]
pub enum IpErr {
    WrongPartCount,
    BadOctet,
    OutOfRange,
}

pub fn parse_ipv4(text: &str) -> Result<u32, IpErr> {
    let parts: Vec<&str> = text.split('.').collect();
    if parts.len() != 4 {
        return Err(IpErr::WrongPartCount);
    }
    let mut addr: u32 = 0;
    for part in parts {
        let b = part.as_bytes();
        if b.is_empty() || (b.len() > 1 && b[0] == b'0') || !b.iter().all(|c| c.is_ascii_digit()) {
            return Err(IpErr::BadOctet);
        }
        let v: u32 = part.parse().unwrap_or(u32::MAX);
        if v > 255 {
            return Err(IpErr::OutOfRange);
        }
        addr = addr * 256 + v;
    }
    Ok(addr)
}
