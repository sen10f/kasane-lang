pub fn matrix_trace(m: &[i32], n: usize) -> Option<i32> {
    if m.len() != n * n {
        return None;
    }
    Some((0..n).map(|i| m[i * n + i]).sum())
}
