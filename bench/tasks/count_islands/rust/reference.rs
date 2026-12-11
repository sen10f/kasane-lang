pub fn count_islands(grid: &[u8], w: usize) -> usize {
    if w == 0 || grid.len() % w != 0 {
        return 0;
    }
    let h = grid.len() / w;
    let mut seen = vec![false; grid.len()];
    let mut count = 0;
    for start in 0..grid.len() {
        if grid[start] != 1 || seen[start] {
            continue;
        }
        count += 1;
        let mut stack = vec![start];
        seen[start] = true;
        while let Some(cur) = stack.pop() {
            let (x, y) = (cur % w, cur / w);
            let mut next = Vec::new();
            if x > 0 {
                next.push(cur - 1);
            }
            if x + 1 < w {
                next.push(cur + 1);
            }
            if y > 0 {
                next.push(cur - w);
            }
            if y + 1 < h {
                next.push(cur + w);
            }
            for n in next {
                if grid[n] == 1 && !seen[n] {
                    seen[n] = true;
                    stack.push(n);
                }
            }
        }
    }
    count
}
