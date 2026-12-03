pub fn count_digits(text: &str) -> u32 {
    text.bytes().filter(|b| b.is_ascii_digit()).count() as u32
}
