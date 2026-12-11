#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_ok() {
        assert_eq!(rle_decoded_len("3a2b"), Some(5));
        assert_eq!(rle_decoded_len("12x"), Some(12));
        assert_eq!(rle_decoded_len(""), Some(0));
        assert_eq!(rle_decoded_len("0a1b"), Some(1));
        assert_eq!(rle_decoded_len("10a10b10c"), Some(30));
    }

    #[test]
    fn test_none() {
        assert_eq!(rle_decoded_len("a"), None);
        assert_eq!(rle_decoded_len("3"), None);
        assert_eq!(rle_decoded_len("3a2"), None);
        assert_eq!(rle_decoded_len("abc"), None);
        assert_eq!(rle_decoded_len("4294967295a1b"), None);
        assert_eq!(rle_decoded_len("99999999999a"), None);
    }
}
