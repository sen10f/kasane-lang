#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(is_symmetric(&[1, 2, 2, 1], 2), true);
        assert_eq!(is_symmetric(&[1, 2, 3, 1], 2), false);
        assert_eq!(is_symmetric(&[5], 1), true);
        assert_eq!(is_symmetric(&[], 0), true);
    }

    #[test]
    fn test_edges() {
        assert_eq!(is_symmetric(&[1, 2, 3], 2), false);
        assert_eq!(is_symmetric(&[1, 7, 9, 7, 2, 4, 9, 4, 3], 3), true);
        assert_eq!(is_symmetric(&[1, 7, 9, 7, 2, 4, 8, 4, 3], 3), false);
    }
}
