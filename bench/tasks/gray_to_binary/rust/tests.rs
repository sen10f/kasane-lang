#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(gray_to_binary(0), 0);
        assert_eq!(gray_to_binary(1), 1);
        assert_eq!(gray_to_binary(3), 2);
        assert_eq!(gray_to_binary(2), 3);
        assert_eq!(gray_to_binary(6), 4);
    }

    #[test]
    fn test_edges() {
        assert_eq!(gray_to_binary(7), 5);
        assert_eq!(gray_to_binary(5), 6);
        assert_eq!(gray_to_binary(4), 7);
        assert_eq!(gray_to_binary(8), 15);
        assert_eq!(gray_to_binary(2147483648), 4294967295);
    }
}
