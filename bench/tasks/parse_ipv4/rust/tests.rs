#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(parse_ipv4("192.168.1.1"), Ok(3232235777));
        assert_eq!(parse_ipv4("0.0.0.0"), Ok(0));
        assert_eq!(parse_ipv4("255.255.255.255"), Ok(4294967295));
        assert_eq!(parse_ipv4("10.0.0.1"), Ok(167772161));
        assert_eq!(parse_ipv4("1.2.3"), Err(IpErr::WrongPartCount));
        assert_eq!(parse_ipv4("1.2.3.4.5"), Err(IpErr::WrongPartCount));
        assert_eq!(parse_ipv4(""), Err(IpErr::WrongPartCount));
        assert_eq!(parse_ipv4("1.2.3.x"), Err(IpErr::BadOctet));
    }

    #[test]
    fn test_edges() {
        assert_eq!(parse_ipv4("1..3.4"), Err(IpErr::BadOctet));
        assert_eq!(parse_ipv4("01.2.3.4"), Err(IpErr::BadOctet));
        assert_eq!(parse_ipv4("256.1.1.1"), Err(IpErr::OutOfRange));
        assert_eq!(parse_ipv4("1.2.3.999"), Err(IpErr::OutOfRange));
        assert_eq!(parse_ipv4("999.x.1.1"), Err(IpErr::OutOfRange));
        assert_eq!(parse_ipv4("x.999.1.1"), Err(IpErr::BadOctet));
        assert_eq!(parse_ipv4("1.2.3.-4"), Err(IpErr::BadOctet));
    }
}
