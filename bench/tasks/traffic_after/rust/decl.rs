#[derive(Debug, PartialEq)]
pub enum Light { Red, Green, Yellow }
pub fn traffic_after(start: Light, steps: u32) -> Light
