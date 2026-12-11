pub fn max_subarray_sum(xs: &[i32]) -> i32 {
    let mut best = 0;
    let mut cur = 0;
    for (i, &x) in xs.iter().enumerate() {
        cur = if i == 0 || cur < 0 { x } else { cur + x };
        if i == 0 || cur > best {
            best = cur;
        }
    }
    best
}
