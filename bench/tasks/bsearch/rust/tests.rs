#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_found() {
        assert_eq!(bsearch(&[1, 3, 5, 7, 9], 7), Some(3));
        assert_eq!(bsearch(&[1, 3, 5, 7, 9], 1), Some(0));
        assert_eq!(bsearch(&[1, 3, 5, 7, 9], 9), Some(4));
    }

    #[test]
    fn test_missing() {
        assert_eq!(bsearch(&[1, 3, 5, 7, 9], 4), None);
        assert_eq!(bsearch(&[2], 2), Some(0));
        assert_eq!(bsearch(&[2], 3), None);
    }
}
