#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(life_next(&[0, 1, 0, 0, 1, 0, 0, 1, 0], 3, 1, 1), true);
        assert_eq!(life_next(&[0, 1, 0, 0, 1, 0, 0, 1, 0], 3, 0, 1), true);
        assert_eq!(life_next(&[0, 1, 0, 0, 1, 0, 0, 1, 0], 3, 1, 0), false);
        assert_eq!(life_next(&[0, 1, 0, 0, 1, 0, 0, 1, 0], 3, 0, 0), false);
        assert_eq!(life_next(&[1, 1, 1, 1], 2, 0, 0), true);
    }

    #[test]
    fn test_edges() {
        assert_eq!(life_next(&[1, 1, 1, 1, 1, 1, 1, 1, 1], 3, 1, 1), false);
        assert_eq!(life_next(&[1, 0, 0, 0], 2, 0, 0), false);
        assert_eq!(life_next(&[1, 1, 0, 0, 0, 0, 0, 0, 0], 3, 1, 1), false);
        assert_eq!(life_next(&[1, 1, 1, 0, 0, 0, 0, 0, 0], 3, 1, 1), true);
    }
}
