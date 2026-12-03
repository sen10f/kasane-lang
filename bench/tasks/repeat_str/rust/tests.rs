#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(repeat_str("ab", 3).as_str(), "ababab");
        assert_eq!(repeat_str("x", 0).as_str(), "");
        assert_eq!(repeat_str("é", 2).as_str(), "éé");
    }
}
