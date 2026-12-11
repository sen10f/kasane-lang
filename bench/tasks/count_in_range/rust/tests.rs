#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(count_in_range(&[1, 3, 5, 7, 9], 3, 7), 3);
        assert_eq!(count_in_range(&[1, 3, 5, 7, 9], 4, 6), 1);
        assert_eq!(count_in_range(&[1, 3, 5, 7, 9], 0, 100), 5);
        assert_eq!(count_in_range(&[1, 3, 5, 7, 9], 10, 20), 0);
        assert_eq!(count_in_range(&[1, 3, 5], 6, 2), 0);
    }

    #[test]
    fn test_edges() {
        assert_eq!(count_in_range(&[], 0, 9), 0);
        assert_eq!(count_in_range(&[2, 2, 2, 3], 2, 2), 3);
        assert_eq!(count_in_range(&[0, 4294967295], 0, 4294967295), 2);
        assert_eq!(count_in_range(&[5], 5, 5), 1);
    }
}
