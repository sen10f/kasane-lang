pub fn to_snake_case(s: &str) -> String {
    let mut out = String::new();
    let mut prev = '_';
    for (i, c) in s.chars().enumerate() {
        if c.is_ascii_uppercase() {
            if i != 0 && prev != '_' {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
        prev = c;
    }
    out
}
