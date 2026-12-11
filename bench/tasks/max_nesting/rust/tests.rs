#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_ok() {
        assert_eq!(max_nesting(""), Some(0));
        assert_eq!(max_nesting("abc"), Some(0));
        assert_eq!(max_nesting("()"), Some(1));
        assert_eq!(max_nesting("()[]{}"), Some(1));
        assert_eq!(max_nesting("a(b[c{d}e]f)g"), Some(3));
        assert_eq!(max_nesting("((())) ()"), Some(3));
    }

    #[test]
    fn test_bad() {
        assert_eq!(max_nesting("("), None);
        assert_eq!(max_nesting(")"), None);
        assert_eq!(max_nesting("(]"), None);
        assert_eq!(max_nesting("([)]"), None);
        assert_eq!(max_nesting("(()"), None);
        assert_eq!(max_nesting("())("), None);
    }
}
