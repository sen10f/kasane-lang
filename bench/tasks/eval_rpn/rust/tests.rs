#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_ok() {
        assert_eq!(eval_rpn("3 4 +"), Ok(7));
        assert_eq!(eval_rpn("5 1 2 + 4 * + 3 -"), Ok(14));
        assert_eq!(eval_rpn("  2   3  *  "), Ok(6));
        assert_eq!(eval_rpn("7"), Ok(7));
        assert_eq!(eval_rpn("1 4 -"), Ok(-3));
        assert_eq!(eval_rpn("7 2 /"), Ok(3));
        assert_eq!(eval_rpn("0 7 - 2 /"), Ok(-3));
    }

    #[test]
    fn test_err() {
        assert_eq!(eval_rpn("1 +"), Err(RpnErr::Underflow));
        assert_eq!(eval_rpn("+"), Err(RpnErr::Underflow));
        assert_eq!(eval_rpn("1 x +"), Err(RpnErr::BadToken));
        assert_eq!(eval_rpn("1 2 ^"), Err(RpnErr::BadToken));
        assert_eq!(eval_rpn("4 0 /"), Err(RpnErr::DivByZero));
        assert_eq!(eval_rpn("1 2"), Err(RpnErr::BadResult));
        assert_eq!(eval_rpn(""), Err(RpnErr::BadResult));
        assert_eq!(eval_rpn("1 +  q"), Err(RpnErr::Underflow));
    }
}
