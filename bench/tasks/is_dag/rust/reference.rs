pub fn is_dag(n: usize, edges: &[u32]) -> bool {
    let mut indeg = vec![0u32; n];
    for e in edges.chunks(2) {
        indeg[e[1] as usize] += 1;
    }
    let mut stack: Vec<usize> = (0..n).filter(|&v| indeg[v] == 0).collect();
    let mut removed = 0;
    while let Some(cur) = stack.pop() {
        removed += 1;
        for e in edges.chunks(2) {
            if e[0] as usize == cur {
                let b = e[1] as usize;
                indeg[b] -= 1;
                if indeg[b] == 0 {
                    stack.push(b);
                }
            }
        }
    }
    removed == n
}
