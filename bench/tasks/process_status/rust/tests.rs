#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(exit_code("/bin/true"), 0);
        assert_eq!(exit_code("/bin/false"), 1);
    }
}
