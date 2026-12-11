#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(count_code_lines("let x = 1\nlet y = 2"), 2);
        assert_eq!(count_code_lines("// c\nx\n\n  // d\ny\n"), 2);
        assert_eq!(count_code_lines("x // trailing\n"), 1);
    }

    #[test]
    fn test_edges() {
        assert_eq!(count_code_lines(""), 0);
        assert_eq!(count_code_lines("\n\n"), 0);
        assert_eq!(count_code_lines("  \t\n// only\n"), 0);
        assert_eq!(count_code_lines("/ not a comment\n"), 1);
    }
}
