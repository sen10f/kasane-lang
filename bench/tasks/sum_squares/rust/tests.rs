#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(sum_squares(0), 0);
        assert_eq!(sum_squares(3), 14);
        assert_eq!(sum_squares(10), 385);
    }
}
