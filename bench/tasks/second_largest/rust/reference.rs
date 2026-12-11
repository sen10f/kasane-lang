pub fn second_largest(xs: &[u32]) -> Option<u32> {
    let top = xs.iter().copied().max()?;
    xs.iter().copied().filter(|&x| x < top).max()
}
