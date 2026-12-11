#[derive(Debug, PartialEq)]
pub enum Light {
    Red,
    Green,
    Yellow,
}

pub fn traffic_after(start: Light, steps: u32) -> Light {
    let mut state = start;
    for _ in 0..steps % 3 {
        state = match state {
            Light::Red => Light::Green,
            Light::Green => Light::Yellow,
            Light::Yellow => Light::Red,
        };
    }
    state
}
