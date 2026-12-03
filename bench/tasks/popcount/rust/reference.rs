pub fn popcount(n: u32) -> u32 {
    let mut n = n;
    let mut c = 0;
    while n != 0 {
        c += n & 1;
        n >>= 1;
    }
    c
}
