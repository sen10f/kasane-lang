#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(classify_token(""), TokenKind::Empty);
        assert_eq!(classify_token("123"), TokenKind::Number);
        assert_eq!(classify_token("0"), TokenKind::Number);
        assert_eq!(classify_token("foo"), TokenKind::Ident);
        assert_eq!(classify_token("_x1"), TokenKind::Ident);
        assert_eq!(classify_token("+"), TokenKind::Symbol);
        assert_eq!(classify_token("("), TokenKind::Symbol);
        assert_eq!(classify_token("~"), TokenKind::Symbol);
    }

    #[test]
    fn test_edges() {
        assert_eq!(classify_token("1a"), TokenKind::Other);
        assert_eq!(classify_token("a-b"), TokenKind::Other);
        assert_eq!(classify_token("++"), TokenKind::Other);
        assert_eq!(classify_token(" "), TokenKind::Other);
        assert_eq!(classify_token("é"), TokenKind::Other);
        assert_eq!(classify_token("_"), TokenKind::Ident);
        assert_eq!(classify_token("9_"), TokenKind::Other);
    }
}
