use std::fmt;

/// The sizes one memory works with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Knobs {
    /// How many lines the wake document aims for.
    pub wake_lines: usize,
    /// The longest a memory or a summary may be, in UTF-8 bytes.
    pub entry_bytes: usize,
    /// The most bytes one printed part holds, counting a newline per line.
    pub part_bytes: usize,
    /// The most lines one printed part holds.
    pub part_lines: usize,
}

impl Default for Knobs {
    fn default() -> Self {
        Self {
            wake_lines: 96,
            entry_bytes: 280,
            part_bytes: 20_000,
            part_lines: 500,
        }
    }
}

impl Knobs {
    /// Parses text written now, against this memory's byte limit.
    pub fn entry(&self, text: &str) -> Result<Entry, EntryError> {
        Entry::new(text, self.entry_bytes)
    }
}

/// The text of one memory or one summary: trimmed, non-empty, a single line.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Entry(String);

impl Entry {
    /// Trims `text` and accepts it if it is one non-empty line of at most `max_bytes` bytes.
    ///
    /// The limit holds when text is written. Text read back from storage was checked then, so
    /// a store that loads it passes `usize::MAX` and keeps working after the limit shrinks.
    pub fn new(text: &str, max_bytes: usize) -> Result<Self, EntryError> {
        let text = text.trim_matches(|c: char| c.is_whitespace() || LINE_BREAKS.contains(&c));
        if text.is_empty() {
            return Err(EntryError::Empty);
        }
        let lines = lines(text);
        if lines > 1 {
            return Err(EntryError::Lines(lines));
        }
        if text.len() > max_bytes {
            return Err(EntryError::TooLong {
                bytes: text.len(),
                limit: max_bytes,
            });
        }
        Ok(Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Entry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Every character Python's `str.splitlines` ends a line at.
const LINE_BREAKS: [char; 10] = [
    '\n', '\r', '\x0b', '\x0c', '\x1c', '\x1d', '\x1e', '\u{85}', '\u{2028}', '\u{2029}',
];

/// How many lines `text` spans, counting `\r\n` as one break.
fn lines(text: &str) -> usize {
    let mut count = 1;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if LINE_BREAKS.contains(&c) {
            count += 1;
            if c == '\r' {
                chars.next_if_eq(&'\n');
            }
        }
    }
    count
}

/// Why a text is not an entry. Each message says what to change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryError {
    Empty,
    Lines(usize),
    TooLong { bytes: usize, limit: usize },
}

impl fmt::Display for EntryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("The text is empty. Write one line."),
            Self::Lines(n) => write!(
                f,
                "The text spans {n} lines. Join them into one line, or save each one apart."
            ),
            Self::TooLong { bytes, limit } => write!(
                f,
                "The text is {bytes} bytes, over the limit of {limit}. Shorten it; accented \
                 letters and symbols take two or more bytes each."
            ),
        }
    }
}

impl std::error::Error for EntryError {}
