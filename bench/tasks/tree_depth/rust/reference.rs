pub fn tree_depth(parents: &[u32]) -> Option<u32> {
    let n = parents.len();
    if n == 0 || parents.iter().any(|&p| p as usize >= n) {
        return None;
    }
    if parents.iter().enumerate().filter(|&(i, &p)| p as usize == i).count() != 1 {
        return None;
    }
    let mut best = 0;
    for i in 0..n {
        let (mut cur, mut steps) = (i, 0u32);
        while parents[cur] as usize != cur {
            cur = parents[cur] as usize;
            steps += 1;
            if steps as usize > n {
                return None;
            }
        }
        best = best.max(steps);
    }
    Some(best)
}
