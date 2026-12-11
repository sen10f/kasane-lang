#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        let mut s = MinStack::new();
        assert_eq!(s.min(), None);
        assert!(s.push(5));
        assert!(s.push(3));
        assert!(s.push(7));
        assert_eq!(s.min(), Some(3));
        assert_eq!(s.len(), 3);
    }

    #[test]
    fn test_pop() {
        let mut s = MinStack::new();
        assert!(s.push(2));
        assert!(s.push(1));
        assert!(s.push(4));
        assert_eq!(s.pop(), Some(4));
        assert_eq!(s.min(), Some(1));
        assert_eq!(s.pop(), Some(1));
        assert_eq!(s.min(), Some(2));
        assert_eq!(s.pop(), Some(2));
        assert_eq!(s.pop(), None);
        assert_eq!(s.min(), None);
        assert_eq!(s.len(), 0);
    }

    #[test]
    fn test_dups() {
        let mut s = MinStack::new();
        assert!(s.push(-1));
        assert!(s.push(-1));
        assert_eq!(s.pop(), Some(-1));
        assert_eq!(s.min(), Some(-1));
    }
}
