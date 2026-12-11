#[derive(Debug, PartialEq)]
pub enum ExprErr { Empty, BadChar, Syntax }
pub fn eval_infix(expr: &str) -> Result<i64, ExprErr>
