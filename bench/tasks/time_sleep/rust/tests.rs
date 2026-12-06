#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert!(sleep_at_least(0));
        assert!(sleep_at_least(1));
        assert!(sleep_at_least(20));
    }
}
