pub fn max_nesting(text: &str) -> Option<u32> {
    let mut stack: Vec<u8> = Vec::new();
    let mut best = 0u32;
    for c in text.bytes() {
        match c {
            b'(' | b'[' | b'{' => {
                stack.push(c);
                best = best.max(stack.len() as u32);
            }
            b')' | b']' | b'}' => {
                let want = match c {
                    b')' => b'(',
                    b']' => b'[',
                    _ => b'{',
                };
                if stack.pop() != Some(want) {
                    return None;
                }
            }
            _ => {}
        }
    }
    if stack.is_empty() {
        Some(best)
    } else {
        None
    }
}
