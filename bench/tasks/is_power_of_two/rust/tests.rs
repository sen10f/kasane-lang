#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(is_power_of_two(1), true);
        assert_eq!(is_power_of_two(2), true);
        assert_eq!(is_power_of_two(1024), true);
        assert_eq!(is_power_of_two(2147483648), true);
        assert_eq!(is_power_of_two(0), false);
    }

    #[test]
    fn test_edges() {
        assert_eq!(is_power_of_two(3), false);
        assert_eq!(is_power_of_two(6), false);
        assert_eq!(is_power_of_two(4294967295), false);
        assert_eq!(is_power_of_two(1023), false);
    }
}
