#[derive(Debug, PartialEq)]
pub enum OrderState { New, Paid, Shipped, Delivered, Cancelled }
pub fn order_status(events: &str) -> OrderState
