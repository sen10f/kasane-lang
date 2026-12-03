#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_big() {
        assert_eq!(fib(50), 12_586_269_025);
    }

    #[test]
    fn test_small() {
        assert_eq!(fib(0), 0);
        assert_eq!(fib(1), 1);
        assert_eq!(fib(10), 55);
    }
}
