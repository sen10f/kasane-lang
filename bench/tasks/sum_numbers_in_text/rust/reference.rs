pub fn sum_numbers_in_text(text: &str) -> u64 {
    let mut total = 0u64;
    let mut cur = 0u64;
    for c in text.bytes() {
        if c.is_ascii_digit() {
            cur = cur * 10 + (c - b'0') as u64;
        } else {
            total += cur;
            cur = 0;
        }
    }
    total + cur
}
