#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(bit_runs(0), 0);
        assert_eq!(bit_runs(1), 1);
        assert_eq!(bit_runs(11), 2);
        assert_eq!(bit_runs(5), 2);
        assert_eq!(bit_runs(7), 1);
    }

    #[test]
    fn test_edges() {
        assert_eq!(bit_runs(4294967295), 1);
        assert_eq!(bit_runs(2863311530), 16);
        assert_eq!(bit_runs(1431655765), 16);
        assert_eq!(bit_runs(2147483649), 2);
        assert_eq!(bit_runs(12), 1);
    }
}
