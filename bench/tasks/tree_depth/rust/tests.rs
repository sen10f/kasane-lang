#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(tree_depth(&[0, 0, 0, 1, 1]), Some(2));
        assert_eq!(tree_depth(&[0]), Some(0));
        assert_eq!(tree_depth(&[1, 1, 1]), Some(1));
        assert_eq!(tree_depth(&[0, 0, 1, 2, 3]), Some(4));
        assert_eq!(tree_depth(&[2, 2, 2, 0]), Some(2));
        assert_eq!(tree_depth(&[]), None);
    }

    #[test]
    fn test_edges() {
        assert_eq!(tree_depth(&[1, 0]), None);
        assert_eq!(tree_depth(&[0, 1]), None);
        assert_eq!(tree_depth(&[0, 5]), None);
        assert_eq!(tree_depth(&[0, 2, 1]), None);
        assert_eq!(tree_depth(&[0, 0, 3, 2]), None);
    }
}
