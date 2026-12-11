pub fn reverse_bits(x: u32) -> u32 {
    let (mut src, mut out) = (x, 0u32);
    for _ in 0..32 {
        out = (out << 1) | (src & 1);
        src >>= 1;
    }
    out
}
