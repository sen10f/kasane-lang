pub fn rle_decoded_len(enc: &str) -> Option<u32> {
    let mut total: u32 = 0;
    let mut count: u32 = 0;
    let mut have_count = false;
    for c in enc.bytes() {
        if c.is_ascii_digit() {
            count = count.checked_mul(10)?.checked_add((c - b'0') as u32)?;
            have_count = true;
        } else {
            if !have_count {
                return None;
            }
            total = total.checked_add(count)?;
            count = 0;
            have_count = false;
        }
    }
    if have_count {
        None
    } else {
        Some(total)
    }
}
