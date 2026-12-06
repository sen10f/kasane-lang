#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(loopback_len("hello"), 5);
        assert_eq!(loopback_len(""), 0);
    }

    #[test]
    fn test_long() {
        let msg = "0123456789012345678901234567890123456789012345678901234567890123456789012345678901234567890123456789";
        assert_eq!(loopback_len(msg), 100);
    }
}
