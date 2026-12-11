#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(reachable(4, &[0, 1, 1, 2, 2, 3], 0, 3), true);
        assert_eq!(reachable(4, &[0, 1, 1, 2, 2, 3], 3, 0), false);
        assert_eq!(reachable(3, &[], 1, 1), true);
        assert_eq!(reachable(3, &[], 0, 2), false);
        assert_eq!(reachable(3, &[0, 1, 1, 0], 0, 0), true);
    }

    #[test]
    fn test_edges() {
        assert_eq!(reachable(5, &[0, 1, 2, 3, 3, 4], 0, 4), false);
        assert_eq!(reachable(5, &[0, 1, 1, 0, 1, 2, 3, 4], 2, 0), false);
        assert_eq!(reachable(3, &[0, 1], 0, 3), false);
        assert_eq!(reachable(3, &[0, 1], 5, 1), false);
        assert_eq!(reachable(6, &[0, 1, 1, 2, 2, 0, 2, 3, 3, 4], 0, 4), true);
    }
}
