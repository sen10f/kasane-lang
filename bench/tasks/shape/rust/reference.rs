pub enum Shape {
    Circle(i32),
    Rect(i32, i32),
    Square(i32),
}

pub fn area(s: Shape) -> i32 {
    match s {
        Shape::Circle(r) => 3 * r * r,
        Shape::Rect(w, h) => w * h,
        Shape::Square(s) => s * s,
    }
}
