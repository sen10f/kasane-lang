#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(caesar("abc", 1), "bcd");
        assert_eq!(caesar("xyz", 3), "abc");
        assert_eq!(caesar("Hello, World!", 13), "Uryyb, Jbeyq!");
        assert_eq!(caesar("abc", 0), "abc");
        assert_eq!(caesar("abc", 26), "abc");
    }

    #[test]
    fn test_edges() {
        assert_eq!(caesar("abc", 27), "bcd");
        assert_eq!(caesar("", 5), "");
        assert_eq!(caesar("ZzAa", 1), "AaBb");
        assert_eq!(caesar("123 !?", 4), "123 !?");
    }
}
