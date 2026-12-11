#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_ok() {
        assert_eq!(roman_to_u32("III"), Some(3));
        assert_eq!(roman_to_u32("IV"), Some(4));
        assert_eq!(roman_to_u32("IX"), Some(9));
        assert_eq!(roman_to_u32("LVIII"), Some(58));
        assert_eq!(roman_to_u32("MCMXCIV"), Some(1994));
        assert_eq!(roman_to_u32("MMMCMXCIX"), Some(3999));
        assert_eq!(roman_to_u32("IIII"), Some(4));
        assert_eq!(roman_to_u32("IC"), Some(99));
    }

    #[test]
    fn test_none() {
        assert_eq!(roman_to_u32(""), None);
        assert_eq!(roman_to_u32("ABC"), None);
        assert_eq!(roman_to_u32("xiv"), None);
        assert_eq!(roman_to_u32("XIV "), None);
    }
}
