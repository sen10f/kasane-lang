#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(days_until_warmer(&[73, 74, 75, 71, 69, 72, 76, 73]), 10);
        assert_eq!(days_until_warmer(&[30, 40, 50, 60]), 3);
        assert_eq!(days_until_warmer(&[30, 60, 90]), 2);
        assert_eq!(days_until_warmer(&[90, 80, 70]), 0);
        assert_eq!(days_until_warmer(&[]), 0);
    }

    #[test]
    fn test_edges() {
        assert_eq!(days_until_warmer(&[5]), 0);
        assert_eq!(days_until_warmer(&[5, 5, 5]), 0);
        assert_eq!(days_until_warmer(&[-5, -10, 0]), 3);
        assert_eq!(days_until_warmer(&[1, 2, 1, 2, 3]), 6);
    }
}
