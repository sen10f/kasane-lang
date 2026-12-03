#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(fact_checked(0), Some(1));
        assert_eq!(fact_checked(5), Some(120));
        assert_eq!(fact_checked(20), Some(2_432_902_008_176_640_000));
        assert_eq!(fact_checked(21), None);
    }
}
