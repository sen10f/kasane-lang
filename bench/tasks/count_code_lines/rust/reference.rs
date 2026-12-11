pub fn count_code_lines(src: &str) -> u32 {
    src.split('\n')
        .map(|l| l.trim_matches(|c| c == ' ' || c == '\t'))
        .filter(|t| !t.is_empty() && !t.starts_with("//"))
        .count() as u32
}
