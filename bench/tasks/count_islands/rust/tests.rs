#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(count_islands(&[1, 1, 0, 0, 0, 0, 1, 0, 0, 0, 0, 1], 4), 3);
        assert_eq!(count_islands(&[1, 0, 1, 0, 1, 0, 1, 0, 1], 3), 5);
        assert_eq!(count_islands(&[1, 1, 1, 1, 1, 1, 1, 1, 1], 3), 1);
        assert_eq!(count_islands(&[0, 0, 0, 0], 2), 0);
        assert_eq!(count_islands(&[], 3), 0);
    }

    #[test]
    fn test_edges() {
        assert_eq!(count_islands(&[1, 1, 1], 0), 0);
        assert_eq!(count_islands(&[1, 1, 1], 2), 0);
        assert_eq!(count_islands(&[1, 0, 0, 1], 2), 2);
        assert_eq!(count_islands(&[1, 1, 0, 1, 0, 1, 1, 0, 1, 1], 2), 2);
    }
}
