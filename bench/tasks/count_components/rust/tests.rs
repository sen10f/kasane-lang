#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(count_components(5, &[0, 1, 1, 2, 3, 4]), 2);
        assert_eq!(count_components(4, &[]), 4);
        assert_eq!(count_components(0, &[]), 0);
        assert_eq!(count_components(3, &[0, 1, 1, 2, 0, 2]), 1);
    }

    #[test]
    fn test_edges() {
        assert_eq!(count_components(6, &[0, 1, 2, 3, 4, 5]), 3);
        assert_eq!(count_components(3, &[1, 1]), 3);
        assert_eq!(count_components(7, &[0, 1, 2, 3, 1, 2, 5, 6]), 3);
        assert_eq!(count_components(4, &[3, 0, 2, 1, 1, 0]), 1);
    }
}
