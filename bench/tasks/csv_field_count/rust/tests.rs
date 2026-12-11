#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(csv_field_count("a,b,c"), Some(3));
        assert_eq!(csv_field_count(""), Some(1));
        assert_eq!(csv_field_count("a,,c,"), Some(4));
        assert_eq!(csv_field_count("\"a,b\",c"), Some(2));
        assert_eq!(csv_field_count("x,\"he said \"\"hi, there\"\"\",y"), Some(3));
    }

    #[test]
    fn test_unterminated() {
        assert_eq!(csv_field_count("\"abc"), None);
        assert_eq!(csv_field_count("a,\"b,c"), None);
        assert_eq!(csv_field_count("\"a\",\"b"), None);
        assert_eq!(csv_field_count("\"\""), Some(1));
    }
}
