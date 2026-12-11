#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(is_dag(4, &[0, 1, 1, 2, 2, 3]), true);
        assert_eq!(is_dag(3, &[0, 1, 1, 2, 2, 0]), false);
        assert_eq!(is_dag(2, &[0, 0]), false);
        assert_eq!(is_dag(0, &[]), true);
        assert_eq!(is_dag(3, &[]), true);
    }

    #[test]
    fn test_edges() {
        assert_eq!(is_dag(4, &[0, 1, 0, 2, 1, 3, 2, 3]), true);
        assert_eq!(is_dag(4, &[0, 1, 1, 2, 2, 1]), false);
        assert_eq!(is_dag(5, &[0, 1, 3, 4, 4, 3]), false);
        assert_eq!(is_dag(3, &[2, 1, 1, 0]), true);
    }
}
