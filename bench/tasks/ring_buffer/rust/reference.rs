pub struct Ring {
    items: Vec<u32>,
    capacity: usize,
}

impl Ring {
    pub fn new(capacity: usize) -> Ring {
        Ring { items: Vec::new(), capacity }
    }

    pub fn push(&mut self, v: u32) -> Option<u32> {
        if self.capacity == 0 {
            return Some(v);
        }
        let evicted = if self.items.len() >= self.capacity {
            Some(self.items.remove(0))
        } else {
            None
        };
        self.items.push(v);
        evicted
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn sum(&self) -> u64 {
        self.items.iter().map(|&x| x as u64).sum()
    }
}
