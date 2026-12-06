pub fn tags(xs: &[u64]) -> Vec<u64> {
    xs.iter().map(|&x| cmix::tag(x)).collect()
}
