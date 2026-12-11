#[derive(Debug, PartialEq)]
pub enum DoorState { Open, Closed, Locked }
pub fn door_state(events: &str) -> DoorState
