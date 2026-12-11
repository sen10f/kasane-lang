#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_fill() {
        let mut r = Ring::new(3);
        assert_eq!(r.push(1), None);
        assert_eq!(r.push(2), None);
        assert_eq!(r.push(3), None);
        assert_eq!(r.len(), 3);
        assert_eq!(r.sum(), 6);
    }

    #[test]
    fn test_evict() {
        let mut r = Ring::new(2);
        assert_eq!(r.push(10), None);
        assert_eq!(r.push(20), None);
        assert_eq!(r.push(30), Some(10));
        assert_eq!(r.push(40), Some(20));
        assert_eq!(r.len(), 2);
        assert_eq!(r.sum(), 70);
    }

    #[test]
    fn test_edges() {
        let mut z = Ring::new(0);
        assert_eq!(z.push(5), Some(5));
        assert_eq!(z.len(), 0);
        assert_eq!(z.sum(), 0);
        let mut one = Ring::new(1);
        assert_eq!(one.push(4_294_967_295), None);
        assert_eq!(one.push(7), Some(4_294_967_295));
        assert_eq!(one.sum(), 7);
        let mut big = Ring::new(2);
        assert_eq!(big.push(4_294_967_295), None);
        assert_eq!(big.push(4_294_967_295), None);
        assert_eq!(big.sum(), 8_589_934_590);
    }
}
