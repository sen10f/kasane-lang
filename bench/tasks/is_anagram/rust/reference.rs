fn letter_counts(s: &str) -> [u32; 26] {
    let mut counts = [0u32; 26];
    for c in s.bytes().filter(|c| c.is_ascii_alphabetic()) {
        counts[(c.to_ascii_lowercase() - b'a') as usize] += 1;
    }
    counts
}

pub fn is_anagram(a: &str, b: &str) -> bool {
    letter_counts(a) == letter_counts(b)
}
