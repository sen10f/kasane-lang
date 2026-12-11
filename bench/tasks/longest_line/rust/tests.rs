#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(longest_line("ab\ncdef\ng"), 4);
        assert_eq!(longest_line(""), 0);
        assert_eq!(longest_line("abc"), 3);
        assert_eq!(longest_line("\n\n"), 0);
    }

    #[test]
    fn test_edges() {
        assert_eq!(longest_line("a\n\nbcd\n"), 3);
        assert_eq!(longest_line("é\nab"), 2);
        assert_eq!(longest_line("one\r\ntwo"), 4);
    }
}
