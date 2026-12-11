pub struct Queue {
    items: Vec<u32>,
}

impl Queue {
    pub fn new() -> Queue {
        Queue { items: Vec::new() }
    }

    pub fn push(&mut self, v: u32) -> bool {
        self.items.push(v);
        true
    }

    pub fn pop(&mut self) -> Option<u32> {
        if self.items.is_empty() {
            None
        } else {
            Some(self.items.remove(0))
        }
    }

    pub fn peek(&self) -> Option<u32> {
        self.items.first().copied()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}
