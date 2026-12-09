pub enum Shape {
    Circle(i32),
    Rect { w: i32, h: i32 },
    Square(i32),
}
pub fn area(s: Shape) -> i32
