#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        let mut s = Stack::new();
        assert_eq!(s.push(1), true);
        assert_eq!(s.push(2), true);
        assert_eq!(s.push(3), true);
        assert_eq!(s.len(), 3);
        assert_eq!(s.pop(), Some(3));
        assert_eq!(s.pop(), Some(2));
        assert_eq!(s.len(), 1);
    }

    #[test]
    fn test_empty() {
        let mut s = Stack::new();
        assert_eq!(s.pop(), None);
        assert_eq!(s.len(), 0);
    }
}
