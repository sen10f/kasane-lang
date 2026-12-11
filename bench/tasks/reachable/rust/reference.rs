pub fn reachable(n: usize, edges: &[u32], from: u32, to: u32) -> bool {
    let (f, t) = (from as usize, to as usize);
    if f >= n || t >= n {
        return false;
    }
    let mut seen = vec![false; n];
    let mut stack = vec![f];
    seen[f] = true;
    while let Some(cur) = stack.pop() {
        if cur == t {
            return true;
        }
        for e in edges.chunks(2) {
            let (a, b) = (e[0] as usize, e[1] as usize);
            if a == cur && !seen[b] {
                seen[b] = true;
                stack.push(b);
            }
        }
    }
    false
}
