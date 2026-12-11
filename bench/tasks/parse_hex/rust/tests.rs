#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_ok() {
        assert_eq!(parse_hex("ff"), Some(255));
        assert_eq!(parse_hex("0xFF"), Some(255));
        assert_eq!(parse_hex("0X1a2B"), Some(6699));
        assert_eq!(parse_hex("0"), Some(0));
        assert_eq!(parse_hex("00000000ff"), Some(255));
        assert_eq!(parse_hex("ffffffff"), Some(4_294_967_295));
    }

    #[test]
    fn test_none() {
        assert_eq!(parse_hex(""), None);
        assert_eq!(parse_hex("0x"), None);
        assert_eq!(parse_hex("xyz"), None);
        assert_eq!(parse_hex("12g"), None);
        assert_eq!(parse_hex("0x0x1"), None);
        assert_eq!(parse_hex("100000000"), None);
        assert_eq!(parse_hex("-1"), None);
    }
}
