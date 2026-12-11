#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(day_of_year(2023, 1, 1), Some(1));
        assert_eq!(day_of_year(2023, 12, 31), Some(365));
        assert_eq!(day_of_year(2024, 12, 31), Some(366));
        assert_eq!(day_of_year(2024, 3, 1), Some(61));
        assert_eq!(day_of_year(2023, 3, 1), Some(60));
        assert_eq!(day_of_year(2023, 2, 29), None);
    }

    #[test]
    fn test_edges() {
        assert_eq!(day_of_year(2024, 2, 29), Some(60));
        assert_eq!(day_of_year(2023, 4, 31), None);
        assert_eq!(day_of_year(2023, 0, 5), None);
        assert_eq!(day_of_year(2023, 13, 1), None);
        assert_eq!(day_of_year(2023, 5, 0), None);
    }
}
