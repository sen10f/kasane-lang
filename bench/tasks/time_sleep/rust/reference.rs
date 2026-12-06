use std::time::{Duration, Instant};

pub fn sleep_at_least(ms: u64) -> bool {
    let start = Instant::now();
    std::thread::sleep(Duration::from_millis(ms));
    start.elapsed() >= Duration::from_millis(ms)
}
