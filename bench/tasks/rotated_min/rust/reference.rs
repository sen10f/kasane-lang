pub fn rotated_min(xs: &[i32]) -> Option<i32> {
    if xs.is_empty() {
        return None;
    }
    let (mut lo, mut hi) = (0, xs.len() - 1);
    while lo < hi {
        let mid = lo + (hi - lo) / 2;
        if xs[mid] > xs[hi] {
            lo = mid + 1;
        } else {
            hi = mid;
        }
    }
    Some(xs[lo])
}
