#[derive(Debug, PartialEq)]
pub enum OrderState {
    New,
    Paid,
    Shipped,
    Delivered,
    Cancelled,
}

pub fn order_status(events: &str) -> OrderState {
    let mut state = OrderState::New;
    for c in events.bytes() {
        state = match (state, c) {
            (OrderState::New, b'p') => OrderState::Paid,
            (OrderState::New, b'c') | (OrderState::Paid, b'c') => OrderState::Cancelled,
            (OrderState::Paid, b's') => OrderState::Shipped,
            (OrderState::Shipped, b'd') => OrderState::Delivered,
            (s, _) => s,
        };
    }
    state
}
