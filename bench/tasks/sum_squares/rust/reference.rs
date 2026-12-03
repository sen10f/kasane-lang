pub fn sum_squares(n: u32) -> u64 {
    let mut v: Vec<u64> = Vec::new();
    for i in 1..=n as u64 {
        v.push(i * i);
    }
    v.iter().sum()
}
