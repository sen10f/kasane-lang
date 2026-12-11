#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(run_commands("inc 5;dec 2;mul 3"), Ok(9));
        assert_eq!(run_commands("inc 4"), Ok(4));
        assert_eq!(run_commands(""), Ok(0));
        assert_eq!(run_commands("inc 3;neg"), Ok(-3));
        assert_eq!(run_commands("dec 10;neg;neg"), Ok(-10));
        assert_eq!(run_commands("mul 5"), Ok(0));
        assert_eq!(run_commands("jump 1"), Err(CmdErr::Unknown));
        assert_eq!(run_commands("inc 1;;inc 2"), Err(CmdErr::Unknown));
    }

    #[test]
    fn test_edges() {
        assert_eq!(run_commands("inc"), Err(CmdErr::MissingArg));
        assert_eq!(run_commands("inc 1;mul"), Err(CmdErr::MissingArg));
        assert_eq!(run_commands("inc x"), Err(CmdErr::BadArg));
        assert_eq!(run_commands("neg 1"), Err(CmdErr::BadArg));
        assert_eq!(run_commands("inc 1 2"), Err(CmdErr::BadArg));
        assert_eq!(run_commands("inc 1;bad;inc"), Err(CmdErr::Unknown));
        assert_eq!(run_commands("Inc 1"), Err(CmdErr::Unknown));
    }
}
