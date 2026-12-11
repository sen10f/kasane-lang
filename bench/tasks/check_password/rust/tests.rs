#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(check_password("Abcdefg1"), Ok(()));
        assert_eq!(check_password("Passw0rdLong"), Ok(()));
        assert_eq!(check_password("Ab1"), Err(PwErr::TooShort));
        assert_eq!(check_password("abcdefgh"), Err(PwErr::NoDigit));
        assert_eq!(check_password("ABCDEFG"), Err(PwErr::TooShort));
        assert_eq!(check_password("abcdefg1"), Err(PwErr::NoUpper));
    }

    #[test]
    fn test_edges() {
        assert_eq!(check_password("ABCDEFGH"), Err(PwErr::NoDigit));
        assert_eq!(check_password(""), Err(PwErr::TooShort));
        assert_eq!(check_password("1234567"), Err(PwErr::TooShort));
        assert_eq!(check_password("12345678"), Err(PwErr::NoUpper));
        assert_eq!(check_password("éééé1234"), Err(PwErr::NoUpper));
    }
}
