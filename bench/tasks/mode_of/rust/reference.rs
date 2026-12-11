pub fn mode_of(xs: &[u32]) -> Option<u32> {
    let mut best: Option<(u32, usize)> = None;
    for &x in xs {
        let count = xs.iter().filter(|&&y| y == x).count();
        match best {
            Some((b, bc)) if count < bc || (count == bc && x >= b) => {}
            _ => best = Some((x, count)),
        }
    }
    best.map(|(v, _)| v)
}
