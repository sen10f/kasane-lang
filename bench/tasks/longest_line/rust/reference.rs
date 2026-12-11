pub fn longest_line(text: &str) -> usize {
    text.split('\n').map(|l| l.len()).max().unwrap_or(0)
}
