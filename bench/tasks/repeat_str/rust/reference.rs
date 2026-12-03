pub fn repeat_str(s: &str, n: u32) -> String {
    let mut out = String::new();
    for _ in 0..n {
        out.push_str(s);
    }
    out
}
