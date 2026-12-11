#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_ok() {
        assert_eq!(sum_csv("1,2,3"), Ok(6));
        assert_eq!(sum_csv("42"), Ok(42));
        assert_eq!(sum_csv(""), Ok(0));
        assert_eq!(sum_csv("4294967295,0"), Ok(4_294_967_295));
    }

    #[test]
    fn test_err() {
        assert_eq!(sum_csv("1,,2"), Err(CsvErr::EmptyField));
        assert_eq!(sum_csv("1,2,"), Err(CsvErr::EmptyField));
        assert_eq!(sum_csv(","), Err(CsvErr::EmptyField));
        assert_eq!(sum_csv("1,x,3"), Err(CsvErr::BadNumber));
        assert_eq!(sum_csv("1,-2"), Err(CsvErr::BadNumber));
        assert_eq!(sum_csv("1, 2"), Err(CsvErr::BadNumber));
        assert_eq!(sum_csv("4294967296"), Err(CsvErr::Overflow));
        assert_eq!(sum_csv("4294967295,1"), Err(CsvErr::Overflow));
        assert_eq!(sum_csv("a,,"), Err(CsvErr::BadNumber));
    }
}
