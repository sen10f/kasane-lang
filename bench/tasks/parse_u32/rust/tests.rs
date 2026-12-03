#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_bad() {
        assert_eq!(parse_u32(""), None);
        assert_eq!(parse_u32("12a"), None);
        assert_eq!(parse_u32("4294967296"), None);
    }

    #[test]
    fn test_ok() {
        assert_eq!(parse_u32("123"), Some(123));
        assert_eq!(parse_u32("0"), Some(0));
        assert_eq!(parse_u32("4294967295"), Some(4_294_967_295));
    }
}
