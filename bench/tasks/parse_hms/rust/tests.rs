#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(parse_hms("00:00:00"), Some(0));
        assert_eq!(parse_hms("01:02:03"), Some(3723));
        assert_eq!(parse_hms("23:59:59"), Some(86399));
        assert_eq!(parse_hms("12:00:00"), Some(43200));
        assert_eq!(parse_hms("24:00:00"), None);
        assert_eq!(parse_hms("12:60:00"), None);
        assert_eq!(parse_hms("12:00:60"), None);
    }

    #[test]
    fn test_edges() {
        assert_eq!(parse_hms("1:02:03"), None);
        assert_eq!(parse_hms("01:02"), None);
        assert_eq!(parse_hms("01-02-03"), None);
        assert_eq!(parse_hms("01:02:0x"), None);
        assert_eq!(parse_hms("001:02:03"), None);
        assert_eq!(parse_hms(""), None);
    }
}
