#[derive(Debug, PartialEq)]
pub enum RpnErr { Underflow, BadToken, DivByZero, BadResult }
pub fn eval_rpn(expr: &str) -> Result<i32, RpnErr>
