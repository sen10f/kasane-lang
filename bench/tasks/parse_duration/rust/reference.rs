pub fn parse_duration(text: &str) -> Option<u32> {
    if text.is_empty() {
        return None;
    }
    let mut total: u32 = 0;
    let mut num: u32 = 0;
    let mut have_num = false;
    let mut last = 0;
    for c in text.bytes() {
        if c.is_ascii_digit() {
            num = num.checked_mul(10)?.checked_add((c - b'0') as u32)?;
            have_num = true;
        } else {
            let (rank, mult) = match c {
                b'h' => (1, 3600),
                b'm' => (2, 60),
                b's' => (3, 1),
                _ => return None,
            };
            if !have_num || rank <= last {
                return None;
            }
            total = total.checked_add(num.checked_mul(mult)?)?;
            last = rank;
            num = 0;
            have_num = false;
        }
    }
    if have_num {
        None
    } else {
        Some(total)
    }
}
