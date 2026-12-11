#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(is_leap_year(2024), true);
        assert_eq!(is_leap_year(2023), false);
        assert_eq!(is_leap_year(1900), false);
        assert_eq!(is_leap_year(2000), true);
    }

    #[test]
    fn test_edges() {
        assert_eq!(is_leap_year(2100), false);
        assert_eq!(is_leap_year(4), true);
        assert_eq!(is_leap_year(1), false);
        assert_eq!(is_leap_year(2400), true);
    }
}
