pub fn min_path_sum(grid: &[u32], w: usize) -> Option<u32> {
    if w == 0 || grid.is_empty() || grid.len() % w != 0 {
        return None;
    }
    let h = grid.len() / w;
    let mut best = vec![0u32; grid.len()];
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            best[i] = grid[i]
                + match (x, y) {
                    (0, 0) => 0,
                    (_, 0) => best[i - 1],
                    (0, _) => best[i - w],
                    _ => best[i - 1].min(best[i - w]),
                };
        }
    }
    Some(best[grid.len() - 1])
}
