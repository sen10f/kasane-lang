pub fn fact_checked(n: u64) -> Option<u64> {
    if n == 0 {
        return Some(1);
    }
    fact_checked(n - 1)?.checked_mul(n)
}
