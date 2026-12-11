#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(visible_buildings(&[3, 1, 4, 1, 5]), 3);
        assert_eq!(visible_buildings(&[5, 4, 3]), 1);
        assert_eq!(visible_buildings(&[1, 2, 3, 4]), 4);
        assert_eq!(visible_buildings(&[2, 2, 2]), 1);
    }

    #[test]
    fn test_edges() {
        assert_eq!(visible_buildings(&[]), 0);
        assert_eq!(visible_buildings(&[0, 0]), 0);
        assert_eq!(visible_buildings(&[0, 1, 0, 2]), 2);
        assert_eq!(visible_buildings(&[7]), 1);
    }
}
