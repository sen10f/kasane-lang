#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(count_sentences("Hi! How are you? Fine."), 3);
        assert_eq!(count_sentences("Wait... what?!"), 2);
        assert_eq!(count_sentences("No terminator"), 0);
        assert_eq!(count_sentences(""), 0);
        assert_eq!(count_sentences("..."), 0);
    }

    #[test]
    fn test_edges() {
        assert_eq!(count_sentences("A.B.C."), 3);
        assert_eq!(count_sentences("Hello!!!"), 1);
        assert_eq!(count_sentences("  . ! ? "), 0);
        assert_eq!(count_sentences("one. two"), 1);
        assert_eq!(count_sentences("ok?! yes."), 2);
    }
}
