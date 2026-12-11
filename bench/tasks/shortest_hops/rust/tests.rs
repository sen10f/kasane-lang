#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(shortest_hops(5, &[0, 1, 1, 2, 2, 3, 3, 4], 0, 4), Some(4));
        assert_eq!(shortest_hops(5, &[0, 1, 1, 2, 2, 3, 3, 4, 0, 4], 0, 3), Some(2));
        assert_eq!(shortest_hops(3, &[], 1, 1), Some(0));
        assert_eq!(shortest_hops(4, &[0, 1, 2, 3], 0, 3), None);
        assert_eq!(shortest_hops(4, &[1, 0], 0, 1), Some(1));
    }

    #[test]
    fn test_edges() {
        assert_eq!(shortest_hops(4, &[0, 1], 0, 4), None);
        assert_eq!(shortest_hops(4, &[0, 1], 9, 1), None);
        assert_eq!(shortest_hops(6, &[0, 1, 0, 2, 1, 3, 2, 3, 3, 4, 4, 5], 0, 5), Some(4));
        assert_eq!(shortest_hops(3, &[0, 0, 0, 1], 0, 1), Some(1));
    }
}
