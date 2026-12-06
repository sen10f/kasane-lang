pub fn sum_in_thread(n: u64) -> u64 {
    let spawned = std::thread::Builder::new().spawn(move || {
        let mut total = 0u64;
        for i in 1..=n {
            total = total.wrapping_add(i);
        }
        total
    });
    match spawned {
        Ok(h) => h.join().unwrap_or(0),
        Err(_) => 0,
    }
}
