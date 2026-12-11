pub fn neighbor_sum(grid: &[u32], w: usize, h: usize, x: usize, y: usize) -> Option<u32> {
    if grid.len() != w * h || x >= w || y >= h {
        return None;
    }
    let mut sum = 0;
    if x > 0 {
        sum += grid[y * w + x - 1];
    }
    if x + 1 < w {
        sum += grid[y * w + x + 1];
    }
    if y > 0 {
        sum += grid[(y - 1) * w + x];
    }
    if y + 1 < h {
        sum += grid[(y + 1) * w + x];
    }
    Some(sum)
}
