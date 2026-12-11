#[derive(Debug, PartialEq)]
pub enum CmdErr { Unknown, MissingArg, BadArg }
pub fn run_commands(cmds: &str) -> Result<i32, CmdErr>
