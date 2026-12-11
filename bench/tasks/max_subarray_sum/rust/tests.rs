#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(max_subarray_sum(&[-2, 1, -3, 4, -1, 2, 1, -5, 4]), 6);
        assert_eq!(max_subarray_sum(&[1, 2, 3]), 6);
        assert_eq!(max_subarray_sum(&[5, -9, 6]), 6);
    }

    #[test]
    fn test_edges() {
        assert_eq!(max_subarray_sum(&[]), 0);
        assert_eq!(max_subarray_sum(&[-3, -1, -2]), -1);
        assert_eq!(max_subarray_sum(&[-7]), -7);
        assert_eq!(max_subarray_sum(&[0, 0]), 0);
    }
}
