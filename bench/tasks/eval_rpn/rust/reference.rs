#[derive(Debug, PartialEq)]
pub enum RpnErr {
    Underflow,
    BadToken,
    DivByZero,
    BadResult,
}

pub fn eval_rpn(expr: &str) -> Result<i32, RpnErr> {
    let mut stack: Vec<i32> = Vec::new();
    for tok in expr.split(' ').filter(|t| !t.is_empty()) {
        if !tok.is_empty() && tok.bytes().all(|c| c.is_ascii_digit()) {
            let mut acc: i32 = 0;
            for c in tok.bytes() {
                acc = acc * 10 + (c - b'0') as i32;
            }
            stack.push(acc);
            continue;
        }
        if !matches!(tok, "+" | "-" | "*" | "/") {
            return Err(RpnErr::BadToken);
        }
        let b = stack.pop().ok_or(RpnErr::Underflow)?;
        let a = stack.pop().ok_or(RpnErr::Underflow)?;
        let r = match tok {
            "+" => a + b,
            "-" => a - b,
            "*" => a * b,
            _ => {
                if b == 0 {
                    return Err(RpnErr::DivByZero);
                }
                a / b
            }
        };
        stack.push(r);
    }
    if stack.len() == 1 {
        Ok(stack[0])
    } else {
        Err(RpnErr::BadResult)
    }
}
