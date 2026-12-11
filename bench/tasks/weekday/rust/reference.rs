fn dim(year: u32, month: u32) -> u32 {
    match month {
        2 => if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) { 29 } else { 28 },
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

pub fn weekday(year: u32, month: u32, day: u32) -> u32 {
    let y = year - 1;
    let days = y * 365 + y / 4 - y / 100 + y / 400 + day + (1..month).map(|m| dim(year, m)).sum::<u32>();
    (days - 1) % 7
}
