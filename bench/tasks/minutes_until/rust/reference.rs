fn minute_of_day(t: &str) -> Option<u32> {
    let b = t.as_bytes();
    if b.len() != 5 || b[2] != b':' {
        return None;
    }
    let d = |i: usize| -> Option<u32> { if b[i].is_ascii_digit() { Some((b[i] - b'0') as u32) } else { None } };
    let h = d(0)? * 10 + d(1)?;
    let m = d(3)? * 10 + d(4)?;
    if h > 23 || m > 59 {
        return None;
    }
    Some(h * 60 + m)
}

pub fn minutes_until(a: &str, b: &str) -> Option<u32> {
    let (x, y) = (minute_of_day(a)?, minute_of_day(b)?);
    Some(if y >= x { y - x } else { y + 1440 - x })
}
