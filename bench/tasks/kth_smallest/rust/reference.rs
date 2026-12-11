pub fn kth_smallest(xs: &[i32], k: usize) -> Option<i32> {
    if k == 0 || k > xs.len() {
        return None;
    }
    let mut v = xs.to_vec();
    v.sort();
    Some(v[k - 1])
}
