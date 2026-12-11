pub struct Queue { items: Vec<u32> }
impl Queue {
    pub fn new() -> Queue
    pub fn push(&mut self, v: u32) -> bool
    pub fn pop(&mut self) -> Option<u32>
    pub fn peek(&self) -> Option<u32>
    pub fn len(&self) -> usize
    pub fn is_empty(&self) -> bool
}
