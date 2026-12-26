use std::collections::VecDeque;

/// The newest lines that fit in one reply, collected oldest first. A line offered past a limit
/// pushes the oldest ones out, so a broad search over a long log holds one reply's worth.
#[derive(Clone, Debug)]
pub struct Newest {
    max_lines: usize,
    max_bytes: usize,
    lines: VecDeque<String>,
    bytes: usize,
    offered: u64,
}

impl Newest {
    pub fn new(max_lines: usize, max_bytes: usize) -> Self {
        Self {
            max_lines,
            max_bytes,
            lines: VecDeque::new(),
            bytes: 0,
            offered: 0,
        }
    }

    pub fn push(&mut self, line: String) {
        self.offered += 1;
        self.bytes += line.len() + 1;
        self.lines.push_back(line);
        while self.lines.len() > 1
            && (self.bytes > self.max_bytes || self.lines.len() > self.max_lines)
        {
            let oldest = self.lines.pop_front().expect("more than one line");
            self.bytes -= oldest.len() + 1;
        }
    }

    pub fn clear(&mut self) {
        *self = Self::new(self.max_lines, self.max_bytes);
    }

    pub fn lines(&self) -> impl Iterator<Item = &str> {
        self.lines.iter().map(String::as_str)
    }

    pub fn len(&self) -> usize {
        self.lines.len()
    }

    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// How many lines were offered, kept or not.
    pub fn offered(&self) -> u64 {
        self.offered
    }
}
