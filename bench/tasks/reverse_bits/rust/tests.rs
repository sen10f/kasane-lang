#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(reverse_bits(1), 2147483648);
        assert_eq!(reverse_bits(2147483648), 1);
        assert_eq!(reverse_bits(0), 0);
        assert_eq!(reverse_bits(4294967295), 4294967295);
    }

    #[test]
    fn test_edges() {
        assert_eq!(reverse_bits(6), 1610612736);
        assert_eq!(reverse_bits(43261596), 964176192);
        assert_eq!(reverse_bits(255), 4278190080);
    }
}
