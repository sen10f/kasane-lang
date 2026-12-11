#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(is_pangram("The quick brown fox jumps over the lazy dog"), true);
        assert_eq!(is_pangram("abcdefghijklmnopqrstuvwxyz"), true);
        assert_eq!(is_pangram("ABCDEFGHIJKLMNOPQRSTUVWXYZ"), true);
        assert_eq!(is_pangram("abcdefghijklmnopqrstuvwxy"), false);
    }

    #[test]
    fn test_edges() {
        assert_eq!(is_pangram(""), false);
        assert_eq!(is_pangram("Pack my box with five dozen liquor jugs."), true);
        assert_eq!(is_pangram("hello world"), false);
        assert_eq!(is_pangram("abcdefghijklm 1234567890 nopqrstuvwxy"), false);
    }
}
