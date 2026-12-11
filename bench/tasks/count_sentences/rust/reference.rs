pub fn count_sentences(text: &str) -> usize {
    let mut count = 0;
    let mut has_word = false;
    let mut prev_end = false;
    for c in text.bytes() {
        let end = matches!(c, b'.' | b'!' | b'?');
        if end {
            if has_word && !prev_end {
                count += 1;
                has_word = false;
            }
        } else if c.is_ascii_alphanumeric() {
            has_word = true;
        }
        prev_end = end;
    }
    count
}
