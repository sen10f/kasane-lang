#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(lis_len(&[10, 9, 2, 5, 3, 7, 101, 18]), 4);
        assert_eq!(lis_len(&[0, 1, 0, 3, 2, 3]), 4);
        assert_eq!(lis_len(&[7, 7, 7]), 1);
        assert_eq!(lis_len(&[]), 0);
    }

    #[test]
    fn test_edges() {
        assert_eq!(lis_len(&[1, 2, 3, 4]), 4);
        assert_eq!(lis_len(&[4, 3, 2, 1]), 1);
        assert_eq!(lis_len(&[-2, -1, -3, 0]), 3);
        assert_eq!(lis_len(&[3, 10, 2, 1, 20]), 3);
    }
}
