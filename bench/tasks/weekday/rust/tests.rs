#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(weekday(1, 1, 1), 0);
        assert_eq!(weekday(2024, 1, 1), 0);
        assert_eq!(weekday(2000, 1, 1), 5);
        assert_eq!(weekday(1999, 12, 31), 4);
        assert_eq!(weekday(2024, 2, 29), 3);
    }

    #[test]
    fn test_edges() {
        assert_eq!(weekday(2023, 7, 16), 6);
        assert_eq!(weekday(1970, 1, 1), 3);
        assert_eq!(weekday(2100, 3, 1), 0);
        assert_eq!(weekday(1900, 3, 1), 3);
    }
}
