#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(matrix_trace(&[1, 2, 3, 4], 2), Some(5));
        assert_eq!(matrix_trace(&[1, 0, 0, 0, 2, 0, 0, 0, 3], 3), Some(6));
        assert_eq!(matrix_trace(&[-4], 1), Some(-4));
        assert_eq!(matrix_trace(&[], 0), Some(0));
    }

    #[test]
    fn test_edges() {
        assert_eq!(matrix_trace(&[1, 2, 3], 2), None);
        assert_eq!(matrix_trace(&[1, 2, 3, 4, 5], 2), None);
        assert_eq!(matrix_trace(&[1], 0), None);
    }
}
