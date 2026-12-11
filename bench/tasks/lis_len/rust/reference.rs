pub fn lis_len(xs: &[i32]) -> usize {
    let mut best: Vec<usize> = Vec::new();
    for i in 0..xs.len() {
        let here = (0..i).filter(|&j| xs[j] < xs[i]).map(|j| best[j] + 1).max().unwrap_or(1);
        best.push(here);
    }
    best.into_iter().max().unwrap_or(0)
}
