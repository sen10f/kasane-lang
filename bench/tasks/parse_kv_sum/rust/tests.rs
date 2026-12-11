#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(parse_kv_sum("a=1;b=22;c=3"), Ok(26));
        assert_eq!(parse_kv_sum("x=0"), Ok(0));
        assert_eq!(parse_kv_sum(""), Ok(0));
        assert_eq!(parse_kv_sum("k=5=6"), Err(KvErr::BadValue));
        assert_eq!(parse_kv_sum("a=1;b"), Err(KvErr::MissingEquals));
        assert_eq!(parse_kv_sum("=5"), Err(KvErr::EmptyKey));
        assert_eq!(parse_kv_sum("a=1;=2"), Err(KvErr::EmptyKey));
    }

    #[test]
    fn test_edges() {
        assert_eq!(parse_kv_sum("a="), Err(KvErr::BadValue));
        assert_eq!(parse_kv_sum("a=x"), Err(KvErr::BadValue));
        assert_eq!(parse_kv_sum("a=1;;b=2"), Err(KvErr::MissingEquals));
        assert_eq!(parse_kv_sum("a=4294967295;b=1"), Err(KvErr::BadValue));
        assert_eq!(parse_kv_sum("a=4294967295"), Ok(4294967295));
        assert_eq!(parse_kv_sum("b;=x"), Err(KvErr::MissingEquals));
    }
}
