pub fn sum_of_squares(n: u32) -> u32 {
    (0..n).fold(0, |acc, i| acc + i * i)
}
