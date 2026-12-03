#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(gcd(12, 18), 6);
        assert_eq!(gcd(7, 13), 1);
    }

    #[test]
    fn test_zero() {
        assert_eq!(gcd(0, 5), 5);
        assert_eq!(gcd(9, 0), 9);
    }
}
