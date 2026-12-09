#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(area(Shape::Rect { w: 3, h: 4 }), 12);
        assert_eq!(area(Shape::Circle(2)), 12);
        assert_eq!(area(Shape::Square(5)), 25);
    }
}
