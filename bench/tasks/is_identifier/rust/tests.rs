#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_valid() {
        assert!(is_identifier("foo"));
        assert!(is_identifier("_x1"));
        assert!(is_identifier("A"));
        assert!(is_identifier("snake_case_9"));
    }

    #[test]
    fn test_invalid() {
        assert!(!is_identifier(""));
        assert!(!is_identifier("9lives"));
        assert!(!is_identifier("a-b"));
        assert!(!is_identifier("a b"));
        assert!(!is_identifier("é"));
    }
}
