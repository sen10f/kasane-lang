#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(word_count("hello world"), 2);
        assert_eq!(word_count("  a  b   c "), 3);
        assert_eq!(word_count(""), 0);
        assert_eq!(word_count("one\ntwo\tthree"), 3);
    }
}
