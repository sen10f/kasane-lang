#[derive(Debug, PartialEq)]
pub enum TokenKind { Empty, Number, Ident, Symbol, Other }
pub fn classify_token(s: &str) -> TokenKind
