#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(path_depth("/a/b/c"), Some(3));
        assert_eq!(path_depth("/a/./b/../c"), Some(2));
        assert_eq!(path_depth("/"), Some(0));
        assert_eq!(path_depth("/../.."), Some(0));
        assert_eq!(path_depth("//a///b/"), Some(2));
    }

    #[test]
    fn test_edges() {
        assert_eq!(path_depth("/a/b/../../.."), Some(0));
        assert_eq!(path_depth("/a/../b/../c/d"), Some(2));
        assert_eq!(path_depth("a/b"), None);
        assert_eq!(path_depth(""), None);
        assert_eq!(path_depth("/..."), Some(1));
    }
}
