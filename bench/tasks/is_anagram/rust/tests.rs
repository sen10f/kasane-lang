#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_true() {
        assert!(is_anagram("listen", "silent"));
        assert!(is_anagram("Dormitory", "dirty room"));
        assert!(is_anagram("A gentleman", "Elegant man"));
        assert!(is_anagram("", ""));
        assert!(is_anagram("123", "!?"));
    }

    #[test]
    fn test_false() {
        assert!(!is_anagram("abc", "abd"));
        assert!(!is_anagram("aab", "abb"));
        assert!(!is_anagram("a", ""));
        assert!(!is_anagram("abc", "abcc"));
    }
}
