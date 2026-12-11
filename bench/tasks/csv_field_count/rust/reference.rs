pub fn csv_field_count(line: &str) -> Option<usize> {
    let mut fields = 1;
    let mut quoted = false;
    for c in line.bytes() {
        match c {
            b'"' => quoted = !quoted,
            b',' if !quoted => fields += 1,
            _ => {}
        }
    }
    if quoted {
        None
    } else {
        Some(fields)
    }
}
