#[derive(Clone, Copy, PartialEq)]
enum Gate {
    Locked,
    Unlocked,
    Alarm,
}

pub fn turnstile(events: &str) -> u32 {
    let mut state = Gate::Locked;
    let mut strikes = 0;
    let mut passed = 0;
    for c in events.bytes() {
        match c {
            b'c' => {
                state = if state == Gate::Unlocked || state == Gate::Locked { Gate::Unlocked } else { Gate::Locked };
                strikes = 0;
            }
            b'p' => match state {
                Gate::Unlocked => {
                    passed += 1;
                    state = Gate::Locked;
                }
                Gate::Locked => {
                    strikes += 1;
                    if strikes >= 3 {
                        state = Gate::Alarm;
                    }
                }
                Gate::Alarm => {}
            },
            _ => {}
        }
    }
    passed
}
