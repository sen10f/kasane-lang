#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(sum_in_thread(0), 0);
        assert_eq!(sum_in_thread(1), 1);
        assert_eq!(sum_in_thread(10), 55);
        assert_eq!(sum_in_thread(1000), 500500);
    }
}
