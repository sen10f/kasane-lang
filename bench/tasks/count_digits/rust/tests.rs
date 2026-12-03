#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(count_digits("a1b22c"), 3);
        assert_eq!(count_digits(""), 0);
        assert_eq!(count_digits("abc"), 0);
        assert_eq!(count_digits("2024-11-09"), 8);
    }
}
