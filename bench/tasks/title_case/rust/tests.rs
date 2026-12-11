#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(title_case("hello world"), "Hello World");
        assert_eq!(title_case("hELLO wORLD"), "Hello World");
        assert_eq!(title_case("  a  b "), "  A  B ");
        assert_eq!(title_case(""), "");
    }

    #[test]
    fn test_edges() {
        assert_eq!(title_case("x"), "X");
        assert_eq!(title_case("3d printer"), "3d Printer");
        assert_eq!(title_case("ONE"), "One");
        assert_eq!(title_case("it's fine"), "It's Fine");
    }
}
