#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(second_largest(&[1, 5, 3]), Some(3));
        assert_eq!(second_largest(&[9, 9, 4, 4]), Some(4));
        assert_eq!(second_largest(&[1, 2]), Some(1));
        assert_eq!(second_largest(&[2, 1]), Some(1));
        assert_eq!(second_largest(&[3, 1, 2, 3]), Some(2));
    }

    #[test]
    fn test_none() {
        assert_eq!(second_largest(&[]), None);
        assert_eq!(second_largest(&[7]), None);
        assert_eq!(second_largest(&[7, 7, 7]), None);
    }
}
