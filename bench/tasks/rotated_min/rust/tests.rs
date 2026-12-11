#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(rotated_min(&[4, 5, 6, 7, 0, 1, 2]), Some(0));
        assert_eq!(rotated_min(&[1, 2, 3]), Some(1));
        assert_eq!(rotated_min(&[3, 1, 2]), Some(1));
        assert_eq!(rotated_min(&[2, 3, 1]), Some(1));
    }

    #[test]
    fn test_edges() {
        assert_eq!(rotated_min(&[5]), Some(5));
        assert_eq!(rotated_min(&[2, 1]), Some(1));
        assert_eq!(rotated_min(&[-3, -2, -9, -8]), Some(-9));
        assert_eq!(rotated_min(&[]), None);
    }
}
