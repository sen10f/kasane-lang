pub struct Ring { items: Vec<u32>, capacity: usize }
impl Ring {
    pub fn new(capacity: usize) -> Ring
    pub fn push(&mut self, v: u32) -> Option<u32>
    pub fn len(&self) -> usize
    pub fn sum(&self) -> u64
}
