#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(wrap_line_count("the quick brown fox", 10), 2);
        assert_eq!(wrap_line_count("aaa bbb ccc", 7), 2);
        assert_eq!(wrap_line_count("aaa bbb ccc", 11), 1);
        assert_eq!(wrap_line_count("aaa bbb ccc", 3), 3);
        assert_eq!(wrap_line_count("  a   b  ", 3), 1);
    }

    #[test]
    fn test_edges() {
        assert_eq!(wrap_line_count("", 10), 0);
        assert_eq!(wrap_line_count("   ", 10), 0);
        assert_eq!(wrap_line_count("abcdefghij k", 5), 2);
        assert_eq!(wrap_line_count("a b c d", 0), 4);
    }
}
