pub fn days_until_warmer(temps: &[i32]) -> u32 {
    let mut total = 0;
    for i in 0..temps.len() {
        if let Some(d) = temps[i + 1..].iter().position(|&t| t > temps[i]) {
            total += d as u32 + 1;
        }
    }
    total
}
