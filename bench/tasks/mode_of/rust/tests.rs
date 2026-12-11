#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(mode_of(&[1, 2, 2, 3]), Some(2));
        assert_eq!(mode_of(&[5, 5, 7, 7, 9]), Some(5));
        assert_eq!(mode_of(&[9, 7, 7, 5, 5]), Some(5));
        assert_eq!(mode_of(&[4]), Some(4));
    }

    #[test]
    fn test_edges() {
        assert_eq!(mode_of(&[]), None);
        assert_eq!(mode_of(&[3, 1, 2]), Some(1));
        assert_eq!(mode_of(&[0, 8, 8, 0, 8]), Some(8));
    }
}
