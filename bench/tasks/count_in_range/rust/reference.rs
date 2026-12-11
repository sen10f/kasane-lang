pub fn count_in_range(xs: &[u32], lo: u32, hi: u32) -> usize {
    xs.iter().filter(|&&x| x >= lo && x <= hi).count()
}
