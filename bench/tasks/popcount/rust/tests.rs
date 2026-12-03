#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(popcount(0), 0);
        assert_eq!(popcount(255), 8);
        assert_eq!(popcount(1023), 10);
        assert_eq!(popcount(4_294_967_295), 32);
    }
}
