#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(count_above_mean(&[1, 2, 3, 4]), 2);
        assert_eq!(count_above_mean(&[-2, -1, -1]), 2);
        assert_eq!(count_above_mean(&[1, 1, 2]), 1);
        assert_eq!(count_above_mean(&[-5, -1, 0]), 2);
        assert_eq!(count_above_mean(&[10, 0, 0, 0]), 1);
    }

    #[test]
    fn test_edges() {
        assert_eq!(count_above_mean(&[]), 0);
        assert_eq!(count_above_mean(&[5]), 0);
        assert_eq!(count_above_mean(&[3, 3, 3]), 0);
        assert_eq!(count_above_mean(&[2147483647, 2147483647, 2147483646]), 2);
    }
}
