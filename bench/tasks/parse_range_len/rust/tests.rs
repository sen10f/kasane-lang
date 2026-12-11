#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(parse_range_len("3-7"), Ok(5));
        assert_eq!(parse_range_len("5-5"), Ok(1));
        assert_eq!(parse_range_len("0-0"), Ok(1));
        assert_eq!(parse_range_len("10-100"), Ok(91));
        assert_eq!(parse_range_len("0-4294967294"), Ok(4294967295));
        assert_eq!(parse_range_len("37"), Err(RangeErr::NoDash));
        assert_eq!(parse_range_len(""), Err(RangeErr::NoDash));
    }

    #[test]
    fn test_edges() {
        assert_eq!(parse_range_len("-5"), Err(RangeErr::BadNumber));
        assert_eq!(parse_range_len("5-"), Err(RangeErr::BadNumber));
        assert_eq!(parse_range_len("a-5"), Err(RangeErr::BadNumber));
        assert_eq!(parse_range_len("1-2-3"), Err(RangeErr::BadNumber));
        assert_eq!(parse_range_len("1-99999999999"), Err(RangeErr::BadNumber));
        assert_eq!(parse_range_len("7-3"), Err(RangeErr::Reversed));
        assert_eq!(parse_range_len("1 -2"), Err(RangeErr::BadNumber));
    }
}
