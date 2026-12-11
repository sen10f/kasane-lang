#[derive(Debug, PartialEq)]
pub enum TokenKind {
    Empty,
    Number,
    Ident,
    Symbol,
    Other,
}

pub fn classify_token(s: &str) -> TokenKind {
    let b = s.as_bytes();
    if b.is_empty() {
        TokenKind::Empty
    } else if b.iter().all(|c| c.is_ascii_digit()) {
        TokenKind::Number
    } else if (b[0] == b'_' || b[0].is_ascii_alphabetic()) && b.iter().all(|&c| c == b'_' || c.is_ascii_alphanumeric()) {
        TokenKind::Ident
    } else if b.len() == 1 && b[0].is_ascii_graphic() && !b[0].is_ascii_alphanumeric() {
        TokenKind::Symbol
    } else {
        TokenKind::Other
    }
}
