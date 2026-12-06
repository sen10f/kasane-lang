#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        let _ = std::fs::remove_file("bench_append.txt");
        assert_eq!(append_and_size("bench_append.txt", "ab").unwrap(), 2);
        assert_eq!(append_and_size("bench_append.txt", "cde").unwrap(), 5);
        assert_eq!(append_and_size("bench_append.txt", "").unwrap(), 5);
        let _ = std::fs::remove_file("bench_append.txt");
    }

    #[test]
    fn test_missing_dir() {
        assert!(append_and_size("bench_no_such_dir/a.txt", "a").is_err());
    }
}
