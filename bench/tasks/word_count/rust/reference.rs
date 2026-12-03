pub fn word_count(text: &str) -> u32 {
    text.split_ascii_whitespace().count() as u32
}
