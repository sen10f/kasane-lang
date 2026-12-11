pub fn life_next(grid: &[u8], w: usize, x: usize, y: usize) -> bool {
    let h = grid.len() / w;
    let mut alive = 0;
    for dy in 0..3 {
        for dx in 0..3 {
            if (dx, dy) == (1, 1) || x + dx < 1 || y + dy < 1 {
                continue;
            }
            let (nx, ny) = (x + dx - 1, y + dy - 1);
            if nx < w && ny < h && grid[ny * w + nx] == 1 {
                alive += 1;
            }
        }
    }
    if grid[y * w + x] == 1 {
        alive == 2 || alive == 3
    } else {
        alive == 3
    }
}
