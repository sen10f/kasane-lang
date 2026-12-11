#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_ok() {
        assert_eq!(eval_infix("1+2*3"), Ok(7));
        assert_eq!(eval_infix("2*3+4"), Ok(10));
        assert_eq!(eval_infix("10-4-3"), Ok(3));
        assert_eq!(eval_infix(" 2 * 3 * 4 "), Ok(24));
        assert_eq!(eval_infix("7"), Ok(7));
        assert_eq!(eval_infix("1 2 + 3"), Ok(15));
        assert_eq!(eval_infix("5-2*3"), Ok(-1));
        assert_eq!(eval_infix("2*3-4*5+6"), Ok(-8));
    }

    #[test]
    fn test_err() {
        assert_eq!(eval_infix(""), Err(ExprErr::Empty));
        assert_eq!(eval_infix("   "), Err(ExprErr::Empty));
        assert_eq!(eval_infix("1+a"), Err(ExprErr::BadChar));
        assert_eq!(eval_infix("1+*"), Err(ExprErr::Syntax));
        assert_eq!(eval_infix("+1"), Err(ExprErr::Syntax));
        assert_eq!(eval_infix("1+"), Err(ExprErr::Syntax));
        assert_eq!(eval_infix("1**2"), Err(ExprErr::Syntax));
        assert_eq!(eval_infix("(1)+x"), Err(ExprErr::BadChar));
    }
}
