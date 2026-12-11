#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(version_cmp("1.2.3", "1.2.4"), -1);
        assert_eq!(version_cmp("1.2.10", "1.2.9"), 1);
        assert_eq!(version_cmp("2.0", "10.0"), -1);
        assert_eq!(version_cmp("1.2.3", "1.2.3"), 0);
    }

    #[test]
    fn test_lengths() {
        assert_eq!(version_cmp("1.0", "1.0.0"), 0);
        assert_eq!(version_cmp("1", "1.0.1"), -1);
        assert_eq!(version_cmp("1.1", "1.0.9"), 1);
        assert_eq!(version_cmp("1.02", "1.2"), 0);
        assert_eq!(version_cmp("0", "0.0.0.0"), 0);
    }
}
