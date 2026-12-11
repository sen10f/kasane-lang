pub fn longest_word(text: &str) -> usize {
    text.split(|c: char| c == ' ' || c == '\n' || c == '\t')
        .map(|w| w.len())
        .max()
        .unwrap_or(0)
}
