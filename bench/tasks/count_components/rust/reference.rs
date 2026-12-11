fn find(parent: &[usize], mut x: usize) -> usize {
    while parent[x] != x {
        x = parent[x];
    }
    x
}

pub fn count_components(n: usize, edges: &[u32]) -> usize {
    let mut parent: Vec<usize> = (0..n).collect();
    let mut comps = n;
    for e in edges.chunks(2) {
        let (ra, rb) = (find(&parent, e[0] as usize), find(&parent, e[1] as usize));
        if ra != rb {
            parent[ra] = rb;
            comps -= 1;
        }
    }
    comps
}
