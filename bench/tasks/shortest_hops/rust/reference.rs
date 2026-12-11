use std::collections::VecDeque;

pub fn shortest_hops(n: usize, edges: &[u32], from: u32, to: u32) -> Option<u32> {
    let (f, t) = (from as usize, to as usize);
    if f >= n || t >= n {
        return None;
    }
    let mut dist: Vec<Option<u32>> = vec![None; n];
    let mut queue = VecDeque::new();
    dist[f] = Some(0);
    queue.push_back(f);
    while let Some(cur) = queue.pop_front() {
        for e in edges.chunks(2) {
            let (a, b) = (e[0] as usize, e[1] as usize);
            let other = if a == cur { b } else if b == cur { a } else { continue };
            if dist[other].is_none() {
                dist[other] = Some(dist[cur].unwrap() + 1);
                queue.push_back(other);
            }
        }
    }
    dist[t]
}
