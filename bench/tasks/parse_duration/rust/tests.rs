#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_ok() {
        assert_eq!(parse_duration("1h30m15s"), Some(5415));
        assert_eq!(parse_duration("90s"), Some(90));
        assert_eq!(parse_duration("2h"), Some(7200));
        assert_eq!(parse_duration("5m"), Some(300));
        assert_eq!(parse_duration("1h5s"), Some(3605));
        assert_eq!(parse_duration("0s"), Some(0));
    }

    #[test]
    fn test_none() {
        assert_eq!(parse_duration(""), None);
        assert_eq!(parse_duration("90"), None);
        assert_eq!(parse_duration("h"), None);
        assert_eq!(parse_duration("30m1h"), None);
        assert_eq!(parse_duration("1h1h"), None);
        assert_eq!(parse_duration("1h 5m"), None);
        assert_eq!(parse_duration("1d"), None);
        assert_eq!(parse_duration("1h30"), None);
        assert_eq!(parse_duration("4294967295h"), None);
    }
}
