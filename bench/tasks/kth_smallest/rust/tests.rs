#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(kth_smallest(&[7, 2, 9, 4], 1), Some(2));
        assert_eq!(kth_smallest(&[7, 2, 9, 4], 3), Some(7));
        assert_eq!(kth_smallest(&[7, 2, 9, 4], 4), Some(9));
        assert_eq!(kth_smallest(&[5, 1, 5, 1], 2), Some(1));
        assert_eq!(kth_smallest(&[5, 1, 5, 1], 3), Some(5));
    }

    #[test]
    fn test_edges() {
        assert_eq!(kth_smallest(&[-1, -3, 2], 2), Some(-1));
        assert_eq!(kth_smallest(&[3], 1), Some(3));
        assert_eq!(kth_smallest(&[3, 4], 0), None);
        assert_eq!(kth_smallest(&[3, 4], 3), None);
        assert_eq!(kth_smallest(&[], 1), None);
    }
}
