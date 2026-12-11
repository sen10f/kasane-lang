pub fn luhn_valid(s: &str) -> bool {
    let mut sum = 0u32;
    let mut count = 0u32;
    for c in s.bytes().rev() {
        if c == b' ' {
            continue;
        }
        if !c.is_ascii_digit() {
            return false;
        }
        let mut d = (c - b'0') as u32;
        count += 1;
        if count % 2 == 0 {
            d *= 2;
            if d > 9 {
                d -= 9;
            }
        }
        sum += d;
    }
    count >= 2 && sum % 10 == 0
}
