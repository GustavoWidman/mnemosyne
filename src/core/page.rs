/// Splits lines into consecutive parts of at most `part_lines` lines and `part_bytes` bytes,
/// counting one newline per line. A line longer than `part_bytes` gets a part of its own.
pub fn paginate<S: AsRef<str>>(lines: &[S], part_bytes: usize, part_lines: usize) -> Vec<&[S]> {
    let mut parts = Vec::new();
    let (mut start, mut bytes) = (0, 0);
    for (i, line) in lines.iter().enumerate() {
        let size = line.as_ref().len() + 1;
        if i > start && (i - start >= part_lines || bytes + size > part_bytes) {
            parts.push(&lines[start..i]);
            (start, bytes) = (i, 0);
        }
        bytes += size;
    }
    if start < lines.len() {
        parts.push(&lines[start..]);
    }
    parts
}
