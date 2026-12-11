pub fn path_depth(path: &str) -> Option<usize> {
    if !path.starts_with('/') {
        return None;
    }
    let mut depth = 0usize;
    for part in path.split('/') {
        match part {
            "" | "." => {}
            ".." => depth = depth.saturating_sub(1),
            _ => depth += 1,
        }
    }
    Some(depth)
}
