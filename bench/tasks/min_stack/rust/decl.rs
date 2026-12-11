pub struct MinStack { items: Vec<i32>, mins: Vec<i32> }
impl MinStack {
    pub fn new() -> MinStack
    pub fn push(&mut self, v: i32) -> bool
    pub fn pop(&mut self) -> Option<i32>
    pub fn min(&self) -> Option<i32>
    pub fn len(&self) -> usize
}
