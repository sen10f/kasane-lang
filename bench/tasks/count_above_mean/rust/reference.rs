pub fn count_above_mean(xs: &[i32]) -> usize {
    if xs.is_empty() {
        return 0;
    }
    let sum: i64 = xs.iter().map(|&x| x as i64).sum();
    let n = xs.len() as i64;
    xs.iter().filter(|&&x| x as i64 * n > sum).count()
}
