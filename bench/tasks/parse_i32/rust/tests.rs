#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_ok() {
        assert_eq!(parse_i32("123"), Ok(123));
        assert_eq!(parse_i32("-45"), Ok(-45));
        assert_eq!(parse_i32("+7"), Ok(7));
        assert_eq!(parse_i32("0"), Ok(0));
        assert_eq!(parse_i32("2147483647"), Ok(2_147_483_647));
        assert_eq!(parse_i32("-2147483648"), Ok(-2_147_483_648));
    }

    #[test]
    fn test_err() {
        assert_eq!(parse_i32(""), Err(ParseErr::Empty));
        assert_eq!(parse_i32("-"), Err(ParseErr::Empty));
        assert_eq!(parse_i32("+"), Err(ParseErr::Empty));
        assert_eq!(parse_i32("12x"), Err(ParseErr::InvalidDigit));
        assert_eq!(parse_i32("--1"), Err(ParseErr::InvalidDigit));
        assert_eq!(parse_i32("1 2"), Err(ParseErr::InvalidDigit));
        assert_eq!(parse_i32("2147483648"), Err(ParseErr::Overflow));
        assert_eq!(parse_i32("-2147483649"), Err(ParseErr::Overflow));
        assert_eq!(parse_i32("99999999999999999999999"), Err(ParseErr::Overflow));
    }
}
