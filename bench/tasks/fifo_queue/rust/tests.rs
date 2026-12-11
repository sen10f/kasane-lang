#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_order() {
        let mut q = Queue::new();
        assert!(q.is_empty());
        assert!(q.push(1));
        assert!(q.push(2));
        assert!(q.push(3));
        assert_eq!(q.len(), 3);
        assert_eq!(q.pop(), Some(1));
        assert_eq!(q.pop(), Some(2));
        assert!(!q.is_empty());
    }

    #[test]
    fn test_peek() {
        let mut q = Queue::new();
        assert_eq!(q.peek(), None);
        assert!(q.push(9));
        assert!(q.push(8));
        assert_eq!(q.peek(), Some(9));
        assert_eq!(q.len(), 2);
        assert_eq!(q.pop(), Some(9));
        assert_eq!(q.peek(), Some(8));
    }

    #[test]
    fn test_empty() {
        let mut q = Queue::new();
        assert_eq!(q.pop(), None);
        assert!(q.push(5));
        assert_eq!(q.pop(), Some(5));
        assert_eq!(q.pop(), None);
        assert!(q.is_empty());
    }
}
