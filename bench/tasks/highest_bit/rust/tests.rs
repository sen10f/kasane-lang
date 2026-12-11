#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(highest_bit(1), Some(0));
        assert_eq!(highest_bit(2), Some(1));
        assert_eq!(highest_bit(3), Some(1));
        assert_eq!(highest_bit(255), Some(7));
        assert_eq!(highest_bit(256), Some(8));
    }

    #[test]
    fn test_edges() {
        assert_eq!(highest_bit(2147483648), Some(31));
        assert_eq!(highest_bit(4294967295), Some(31));
        assert_eq!(highest_bit(0), None);
        assert_eq!(highest_bit(1000), Some(9));
    }
}
