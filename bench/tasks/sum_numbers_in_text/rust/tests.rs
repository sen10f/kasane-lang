#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(sum_numbers_in_text("a1b22c333"), 356);
        assert_eq!(sum_numbers_in_text("10 apples and 5 pears"), 15);
        assert_eq!(sum_numbers_in_text("a-5"), 5);
        assert_eq!(sum_numbers_in_text("007"), 7);
    }

    #[test]
    fn test_edges() {
        assert_eq!(sum_numbers_in_text(""), 0);
        assert_eq!(sum_numbers_in_text("no digits"), 0);
        assert_eq!(sum_numbers_in_text("42"), 42);
        assert_eq!(sum_numbers_in_text("12 34"), 46);
        assert_eq!(sum_numbers_in_text("4294967296 1"), 4_294_967_297);
    }
}
