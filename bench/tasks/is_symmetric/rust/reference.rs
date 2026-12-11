pub fn is_symmetric(m: &[i32], n: usize) -> bool {
    m.len() == n * n && (0..n).all(|i| (0..n).all(|j| m[i * n + j] == m[j * n + i]))
}
