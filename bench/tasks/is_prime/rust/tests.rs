#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_big() {
        assert_eq!(is_prime(97), true);
        assert_eq!(is_prime(7919), true);
        assert_eq!(is_prime(7921), false);
    }

    #[test]
    fn test_small() {
        assert_eq!(is_prime(0), false);
        assert_eq!(is_prime(1), false);
        assert_eq!(is_prime(2), true);
        assert_eq!(is_prime(9), false);
    }
}
