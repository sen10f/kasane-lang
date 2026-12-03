pub struct Stack {
    items: Vec<u32>,
}

impl Stack {
    pub fn new() -> Stack {
        Stack { items: Vec::new() }
    }

    pub fn push(&mut self, v: u32) -> bool {
        if self.items.try_reserve(1).is_err() {
            return false;
        }
        self.items.push(v);
        true
    }

    pub fn pop(&mut self) -> Option<u32> {
        self.items.pop()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }
}
