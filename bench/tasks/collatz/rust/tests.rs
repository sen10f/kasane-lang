#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_big() {
        assert_eq!(collatz_steps(27), 111);
    }

    #[test]
    fn test_small() {
        assert_eq!(collatz_steps(1), 0);
        assert_eq!(collatz_steps(6), 8);
    }
}
