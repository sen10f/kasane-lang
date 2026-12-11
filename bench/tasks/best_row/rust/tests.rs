#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(best_row(&[1, 2, 3, 4, 5, 6], 3), Some(1));
        assert_eq!(best_row(&[9, 0, 1, 1, 8, 1, 0, 0], 2), Some(0));
        assert_eq!(best_row(&[-1, -2, -3, -1], 2), Some(0));
        assert_eq!(best_row(&[5, 5, 5, 5], 2), Some(0));
    }

    #[test]
    fn test_edges() {
        assert_eq!(best_row(&[7], 1), Some(0));
        assert_eq!(best_row(&[1, 2, 3], 2), None);
        assert_eq!(best_row(&[1, 2], 0), None);
        assert_eq!(best_row(&[], 3), None);
    }
}
