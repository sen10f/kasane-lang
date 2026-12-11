pub fn wrap_line_count(text: &str, width: usize) -> usize {
    let mut lines = 0;
    let mut cur = 0;
    for word in text.split(' ').filter(|w| !w.is_empty()) {
        let n = word.len();
        if cur == 0 {
            lines += 1;
            cur = n;
        } else if cur + 1 + n <= width {
            cur += 1 + n;
        } else {
            lines += 1;
            cur = n;
        }
    }
    lines
}
