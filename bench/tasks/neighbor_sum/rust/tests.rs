#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(neighbor_sum(&[1, 2, 3, 4, 5, 6, 7, 8, 9], 3, 3, 1, 1), Some(20));
        assert_eq!(neighbor_sum(&[1, 2, 3, 4, 5, 6, 7, 8, 9], 3, 3, 0, 0), Some(6));
        assert_eq!(neighbor_sum(&[1, 2, 3, 4, 5, 6, 7, 8, 9], 3, 3, 2, 2), Some(14));
        assert_eq!(neighbor_sum(&[1, 2, 3, 4, 5, 6], 3, 2, 2, 0), Some(8));
    }

    #[test]
    fn test_edges() {
        assert_eq!(neighbor_sum(&[7], 1, 1, 0, 0), Some(0));
        assert_eq!(neighbor_sum(&[1, 2, 3, 4], 2, 2, 2, 0), None);
        assert_eq!(neighbor_sum(&[1, 2, 3, 4], 2, 2, 0, 2), None);
        assert_eq!(neighbor_sum(&[1, 2, 3], 2, 2, 0, 0), None);
    }
}
