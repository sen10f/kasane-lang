#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(collapse_spaces("a  b   c"), "a b c");
        assert_eq!(collapse_spaces("  lead and trail  "), "lead and trail");
        assert_eq!(collapse_spaces("   "), "");
        assert_eq!(collapse_spaces(""), "");
    }

    #[test]
    fn test_edges() {
        assert_eq!(collapse_spaces("x"), "x");
        assert_eq!(collapse_spaces("a\tb  c"), "a\tb c");
        assert_eq!(collapse_spaces("a\n  b"), "a\n b");
        assert_eq!(collapse_spaces("one two"), "one two");
    }
}
