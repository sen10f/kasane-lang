use std::process::{Command, Stdio};

pub fn exit_code(program: &str) -> i32 {
    let child = Command::new(program).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn();
    match child.and_then(|mut c| c.wait()) {
        Ok(s) => s.code().unwrap_or(-1),
        Err(_) => -1,
    }
}
