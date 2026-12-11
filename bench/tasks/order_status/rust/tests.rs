#[cfg(test)]
mod bench_tests {
    use super::*;

    #[test]
    fn test_basic() {
        assert_eq!(order_status(""), OrderState::New);
        assert_eq!(order_status("p"), OrderState::Paid);
        assert_eq!(order_status("ps"), OrderState::Shipped);
        assert_eq!(order_status("psd"), OrderState::Delivered);
        assert_eq!(order_status("c"), OrderState::Cancelled);
        assert_eq!(order_status("pc"), OrderState::Cancelled);
        assert_eq!(order_status("psc"), OrderState::Shipped);
    }

    #[test]
    fn test_edges() {
        assert_eq!(order_status("s"), OrderState::New);
        assert_eq!(order_status("pd"), OrderState::Paid);
        assert_eq!(order_status("psdc"), OrderState::Delivered);
        assert_eq!(order_status("cp"), OrderState::Cancelled);
        assert_eq!(order_status("xpyszd"), OrderState::Delivered);
        assert_eq!(order_status("ppss"), OrderState::Shipped);
    }
}
