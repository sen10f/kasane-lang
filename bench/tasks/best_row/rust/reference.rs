pub fn best_row(m: &[i32], w: usize) -> Option<usize> {
    if w == 0 || m.is_empty() || m.len() % w != 0 {
        return None;
    }
    let mut best = 0;
    let mut best_sum = 0;
    for (r, row) in m.chunks(w).enumerate() {
        let sum: i32 = row.iter().sum();
        if r == 0 || sum > best_sum {
            best = r;
            best_sum = sum;
        }
    }
    Some(best)
}
