fn dim(year: u32, month: u32) -> u32 {
    match month {
        2 => if year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) { 29 } else { 28 },
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

pub fn day_of_year(year: u32, month: u32, day: u32) -> Option<u32> {
    if !(1..=12).contains(&month) || day < 1 || day > dim(year, month) {
        return None;
    }
    Some(day + (1..month).map(|m| dim(year, m)).sum::<u32>())
}
