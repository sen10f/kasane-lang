pub fn is_palindrome(text: &str) -> bool {
    let b = text.as_bytes();
    b.iter().eq(b.iter().rev())
}
