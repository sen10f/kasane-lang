#[derive(Debug, PartialEq)]
pub enum DoorState {
    Open,
    Closed,
    Locked,
}

pub fn door_state(events: &str) -> DoorState {
    let mut state = DoorState::Closed;
    for c in events.bytes() {
        state = match (state, c) {
            (DoorState::Closed, b'o') => DoorState::Open,
            (DoorState::Open, b'c') | (DoorState::Locked, b'u') => DoorState::Closed,
            (DoorState::Closed, b'l') => DoorState::Locked,
            (s, _) => s,
        };
    }
    state
}
