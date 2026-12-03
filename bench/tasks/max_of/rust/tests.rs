#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(max_of(&[3, 9, 2]), Some(9));
        assert_eq!(max_of(&[5]), Some(5));
        assert_eq!(max_of(&[-4, -1, -7]), Some(-1));
    }

    #[test]
    fn test_empty() {
        let xs = [1i32, 2];
        assert_eq!(max_of(&xs[1..1]), None);
    }
}
