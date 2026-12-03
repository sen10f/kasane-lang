use std::collections::HashMap;

pub fn distinct_count(xs: &[u32]) -> usize {
    let mut m: HashMap<u32, bool> = HashMap::new();
    for &x in xs {
        m.insert(x, true);
    }
    m.len()
}
