#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(distinct_count(&[1, 2, 2, 3, 1]), 3);
        assert_eq!(distinct_count(&[7]), 1);
        assert_eq!(distinct_count(&[5, 5, 5]), 1);
    }
}
