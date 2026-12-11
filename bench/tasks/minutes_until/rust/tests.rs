#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(minutes_until("09:00", "10:30"), Some(90));
        assert_eq!(minutes_until("23:30", "00:15"), Some(45));
        assert_eq!(minutes_until("12:00", "12:00"), Some(0));
        assert_eq!(minutes_until("00:00", "23:59"), Some(1439));
        assert_eq!(minutes_until("23:59", "00:00"), Some(1));
    }

    #[test]
    fn test_edges() {
        assert_eq!(minutes_until("10:30", "09:00"), Some(1350));
        assert_eq!(minutes_until("24:00", "01:00"), None);
        assert_eq!(minutes_until("01:00", "1:00"), None);
        assert_eq!(minutes_until("01:60", "02:00"), None);
        assert_eq!(minutes_until("01:00", "02:00 "), None);
    }
}
