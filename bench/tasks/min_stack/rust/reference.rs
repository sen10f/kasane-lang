pub struct MinStack {
    items: Vec<i32>,
    mins: Vec<i32>,
}

impl MinStack {
    pub fn new() -> MinStack {
        MinStack { items: Vec::new(), mins: Vec::new() }
    }

    pub fn push(&mut self, v: i32) -> bool {
        let low = self.mins.last().map_or(v, |&m| m.min(v));
        self.items.push(v);
        self.mins.push(low);
        true
    }

    pub fn pop(&mut self) -> Option<i32> {
        self.mins.pop();
        self.items.pop()
    }

    pub fn min(&self) -> Option<i32> {
        self.mins.last().copied()
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }
}
