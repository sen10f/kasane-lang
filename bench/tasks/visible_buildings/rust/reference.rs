pub fn visible_buildings(heights: &[u32]) -> usize {
    let mut tallest = 0;
    let mut count = 0;
    for &h in heights {
        if h > tallest {
            tallest = h;
            count += 1;
        }
    }
    count
}
