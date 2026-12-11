#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(min_path_sum(&[1, 3, 1, 1, 5, 1, 4, 2, 1], 3), Some(7));
        assert_eq!(min_path_sum(&[1, 2, 3, 4, 5, 6], 3), Some(12));
        assert_eq!(min_path_sum(&[5], 1), Some(5));
        assert_eq!(min_path_sum(&[1, 2, 3], 3), Some(6));
        assert_eq!(min_path_sum(&[1, 2, 3], 1), Some(6));
    }

    #[test]
    fn test_edges() {
        assert_eq!(min_path_sum(&[1, 100, 1, 1], 2), Some(3));
        assert_eq!(min_path_sum(&[], 2), None);
        assert_eq!(min_path_sum(&[1, 2, 3], 2), None);
        assert_eq!(min_path_sum(&[1], 0), None);
    }
}
