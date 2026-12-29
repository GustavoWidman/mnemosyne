use std::fmt;

/// The text of one memory or one summary: trimmed, non-empty, a single line.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Entry(String);

impl Entry {
    /// Trims `text` and accepts it if it is one line of at most `max_bytes` bytes that holds a
    /// letter or a digit.
    pub fn new(text: &str, max_bytes: usize) -> Result<Self, EntryError> {
        let entry = Self::stored(text)?;
        let text = entry.as_str();
        if !text.chars().any(char::is_alphanumeric) {
            return Err(EntryError::Wordless(text.to_owned()));
        }
        if text.len() > max_bytes {
            return Err(EntryError::TooLong {
                bytes: text.len(),
                limit: max_bytes,
                fits: tail(&text[..text.floor_char_boundary(max_bytes)]),
            });
        }
        Ok(entry)
    }

    /// Text a memory already holds: read from this store, or from a dump of one. Only its shape
    /// is checked again, one non-empty line, so text saved under an older limit or rule still
    /// loads.
    pub fn stored(text: &str) -> Result<Self, EntryError> {
        let text = text.trim_matches(|c: char| c.is_whitespace() || LINE_BREAKS.contains(&c));
        if text.is_empty() {
            return Err(EntryError::Empty);
        }
        let lines = lines(text);
        if lines > 1 {
            return Err(EntryError::Lines(lines));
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

/// The last few words of `text`, enough to find the place in it.
fn tail(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().rev().take(5).collect();
    words.into_iter().rev().collect::<Vec<_>>().join(" ")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EntryError {
    Empty,
    Lines(usize),
    /// Punctuation alone, such as a `-` meant to send the text on stdin.
    Wordless(String),
    TooLong {
        bytes: usize,
        limit: usize,
        /// The last words that fit.
        fits: String,
    },
}

impl fmt::Display for EntryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Empty => f.write_str("The text is empty. Write one line."),
            Self::Lines(n) => write!(
                f,
                "The text spans {n} lines. Join them into one line, or save each one apart."
            ),
            Self::Wordless(text) => write!(
                f,
                "The text is only \"{text}\", with no letter or digit. Write what it says."
            ),
            Self::TooLong { bytes, limit, fits } => write!(
                f,
                "The text is {bytes} bytes, {} over the limit of {limit}. It fits up to \
                 \"{fits}\". Accented letters and symbols take two or more bytes each.",
                bytes - limit
            ),
        }
    }
}

impl std::error::Error for EntryError {}
