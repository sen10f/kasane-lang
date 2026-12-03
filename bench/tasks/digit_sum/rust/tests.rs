#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_err() {
        assert_eq!(digit_sum(""), Err(ParseError::Empty));
        assert_eq!(digit_sum("1x3"), Err(ParseError::BadChar(120)));
        assert_eq!(double_digit_sum(""), Err(ParseError::Empty));
    }

    #[test]
    fn test_ok() {
        assert_eq!(digit_sum("123"), Ok(6));
        assert_eq!(double_digit_sum("123"), Ok(12));
    }
}
