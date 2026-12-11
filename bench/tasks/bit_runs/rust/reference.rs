pub fn bit_runs(x: u32) -> u32 {
    (x & !(x << 1)).count_ones()
}
