#[derive(Debug, PartialEq)]
pub enum ExprErr {
    Empty,
    BadChar,
    Syntax,
}

pub fn eval_infix(expr: &str) -> Result<i64, ExprErr> {
    let chars: Vec<u8> = expr.bytes().filter(|c| !matches!(c, b' ' | b'\t' | b'\n')).collect();
    if chars.is_empty() {
        return Err(ExprErr::Empty);
    }
    if chars.iter().any(|c| !(c.is_ascii_digit() || matches!(c, b'+' | b'-' | b'*'))) {
        return Err(ExprErr::BadChar);
    }
    let mut sum = 0i64;
    let mut term = 0i64;
    let mut op = b'+';
    let mut cur = 0i64;
    let mut have_num = false;
    let mut apply = |op: u8, cur: i64, sum: &mut i64, term: &mut i64| match op {
        b'*' => *term *= cur,
        b'+' => {
            *sum += *term;
            *term = cur;
        }
        _ => {
            *sum += *term;
            *term = -cur;
        }
    };
    for &c in &chars {
        if c.is_ascii_digit() {
            cur = cur * 10 + (c - b'0') as i64;
            have_num = true;
        } else {
            if !have_num {
                return Err(ExprErr::Syntax);
            }
            apply(op, cur, &mut sum, &mut term);
            op = c;
            cur = 0;
            have_num = false;
        }
    }
    if !have_num {
        return Err(ExprErr::Syntax);
    }
    apply(op, cur, &mut sum, &mut term);
    Ok(sum + term)
}
