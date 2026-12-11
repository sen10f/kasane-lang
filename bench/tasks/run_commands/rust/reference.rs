#[derive(Debug, PartialEq)]
pub enum CmdErr {
    Unknown,
    MissingArg,
    BadArg,
}

fn digits_value(s: &str) -> Option<u32> {
    if s.is_empty() || !s.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    s.parse().ok()
}

pub fn run_commands(cmds: &str) -> Result<i32, CmdErr> {
    if cmds.is_empty() {
        return Ok(0);
    }
    let mut value: i32 = 0;
    for cmd in cmds.split(';') {
        let (name, arg) = match cmd.split_once(' ') {
            Some((n, a)) => (n, Some(a)),
            None => (cmd, None),
        };
        if name == "neg" {
            if arg.is_some() {
                return Err(CmdErr::BadArg);
            }
            value = -value;
            continue;
        }
        if !matches!(name, "inc" | "dec" | "mul") {
            return Err(CmdErr::Unknown);
        }
        let text = arg.ok_or(CmdErr::MissingArg)?;
        let n = digits_value(text).and_then(|n| i32::try_from(n).ok()).ok_or(CmdErr::BadArg)?;
        match name {
            "inc" => value += n,
            "dec" => value -= n,
            _ => value *= n,
        }
    }
    Ok(value)
}
