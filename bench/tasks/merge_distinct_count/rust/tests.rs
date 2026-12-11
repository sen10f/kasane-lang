#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(merge_distinct_count(&[1, 3, 5], &[2, 3, 4]), 5);
        assert_eq!(merge_distinct_count(&[1, 1, 2], &[2, 2, 3]), 3);
        assert_eq!(merge_distinct_count(&[], &[]), 0);
        assert_eq!(merge_distinct_count(&[], &[4, 4]), 1);
    }

    #[test]
    fn test_edges() {
        assert_eq!(merge_distinct_count(&[7], &[7]), 1);
        assert_eq!(merge_distinct_count(&[1, 2], &[3, 4]), 4);
        assert_eq!(merge_distinct_count(&[5, 5, 5], &[]), 1);
        assert_eq!(merge_distinct_count(&[0, 4294967295], &[0, 4294967295]), 2);
    }
}
