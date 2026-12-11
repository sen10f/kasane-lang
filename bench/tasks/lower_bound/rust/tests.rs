#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(lower_bound(&[1, 3, 5, 7], 5), 2);
        assert_eq!(lower_bound(&[1, 3, 5, 7], 4), 2);
        assert_eq!(lower_bound(&[1, 3, 5, 7], 0), 0);
        assert_eq!(lower_bound(&[1, 3, 5, 7], 8), 4);
        assert_eq!(lower_bound(&[], 1), 0);
    }

    #[test]
    fn test_edges() {
        assert_eq!(lower_bound(&[2, 2, 2], 2), 0);
        assert_eq!(lower_bound(&[1, 2, 2, 2, 3], 3), 4);
        assert_eq!(lower_bound(&[-5, -1, 0], -1), 1);
        assert_eq!(lower_bound(&[4], 4), 0);
    }
}
