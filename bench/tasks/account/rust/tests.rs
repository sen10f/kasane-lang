#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_ok() {
        let mut a = Account::new(100);
        assert_eq!(a.deposit(50), Ok(()));
        assert_eq!(a.balance(), 150);
        assert_eq!(a.withdraw(150), Ok(()));
        assert_eq!(a.balance(), 0);
    }

    #[test]
    fn test_errors() {
        let mut a = Account::new(10);
        assert_eq!(a.withdraw(11), Err(AcctErr::Insufficient));
        assert_eq!(a.balance(), 10);
        assert_eq!(a.deposit(4_294_967_295), Err(AcctErr::Overflow));
        assert_eq!(a.balance(), 10);
        assert_eq!(a.deposit(4_294_967_285), Ok(()));
        assert_eq!(a.balance(), 4_294_967_295);
        assert_eq!(a.deposit(1), Err(AcctErr::Overflow));
    }
}
