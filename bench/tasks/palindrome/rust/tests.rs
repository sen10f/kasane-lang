#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(is_palindrome("racecar"), true);
        assert_eq!(is_palindrome("abca"), false);
        assert_eq!(is_palindrome(""), true);
        assert_eq!(is_palindrome("a"), true);
        assert_eq!(is_palindrome("abba"), true);
    }
}
