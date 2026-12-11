#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_valid() {
        assert!(luhn_valid("4539 3195 0343 6467"));
        assert!(!luhn_valid("8273 1232 7352 0569"));
        assert!(luhn_valid("059"));
        assert!(luhn_valid("0 0"));
        assert!(luhn_valid("79927398713"));
    }

    #[test]
    fn test_invalid() {
        assert!(!luhn_valid(""));
        assert!(!luhn_valid("0"));
        assert!(!luhn_valid(" 0 "));
        assert!(!luhn_valid("79927398710"));
        assert!(!luhn_valid("1234-5678"));
        assert!(!luhn_valid("0a"));
    }
}
