fn value(c: u8) -> Option<u32> {
    Some(match c {
        b'I' => 1,
        b'V' => 5,
        b'X' => 10,
        b'L' => 50,
        b'C' => 100,
        b'D' => 500,
        b'M' => 1000,
        _ => return None,
    })
}

pub fn roman_to_u32(s: &str) -> Option<u32> {
    if s.is_empty() {
        return None;
    }
    let mut total: i64 = 0;
    let mut prev = 0;
    for c in s.bytes().rev() {
        let v = value(c)?;
        if v < prev {
            total -= v as i64;
        } else {
            total += v as i64;
        }
        prev = v;
    }
    u32::try_from(total).ok()
}
