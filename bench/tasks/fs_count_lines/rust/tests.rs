#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        let p = "bench_lines_a.txt";
        std::fs::write(p, "a\nb\nc\n").unwrap();
        assert_eq!(count_lines(p).unwrap(), 3);
        std::fs::write(p, "a\n\nlast").unwrap();
        assert_eq!(count_lines(p).unwrap(), 3);
        std::fs::write(p, "").unwrap();
        assert_eq!(count_lines(p).unwrap(), 0);
        let _ = std::fs::remove_file(p);
    }

    #[test]
    fn test_missing() {
        assert!(count_lines("bench_lines_missing.txt").is_err());
    }
}
