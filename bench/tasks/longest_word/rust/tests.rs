#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(longest_word("the quick brown fox"), 5);
        assert_eq!(longest_word("a  bb\tccc\ndd"), 3);
    }

    #[test]
    fn test_empty() {
        assert_eq!(longest_word(""), 0);
        assert_eq!(longest_word("  \n\t "), 0);
        assert_eq!(longest_word("x"), 1);
    }
}
