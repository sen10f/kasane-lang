#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        let mut c = Counter::new();
        c.incr();
        c.incr();
        c.incr();
        assert_eq!(c.get(), 3);
    }

    #[test]
    fn test_fresh() {
        let c = Counter::new();
        assert_eq!(c.get(), 0);
    }
}
