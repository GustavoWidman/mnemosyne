use super::{Block, Command, Voice};

/// A request the memory turns down. Each one renders as a reply that says what to run instead.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Refusal {
    /// A wake as of more memories than the log holds.
    Future { t: u64, len: u64 },
    /// A wake part the document does not have.
    NoPart { part: usize, parts: usize },
    /// A zoom into a block that starts past the last memory.
    Outside { block: Block, len: u64 },
    /// A summary of a block whose memories do not all exist yet.
    Incomplete { block: Block, len: u64 },
    /// A summary of a block that already has one.
    Saved { block: Block },
    /// A summary of a block that has to wait: the blocks before it at its size, or its halves,
    /// have no summary yet.
    OutOfOrder { block: Block },
}

impl Refusal {
    pub fn render(&self, voice: &Voice) -> String {
        match *self {
            Self::Future { t, len } => format!(
                "The memory holds {}, so it has no snapshot at {t}. Start over: {}",
                plural(len, "memory", "memories"),
                voice.say(Command::Wake)
            ),
            Self::NoPart { part, parts } => format!(
                "There is no part {part}: the memory prints in {}. Start over: {}",
                plural(parts as u64, "part", "parts"),
                voice.say(Command::Wake)
            ),
            Self::Outside { block, len } => format!(
                "#{block} starts past the last memory; the memory holds {}. Read it: {}",
                plural(len, "memory", "memories"),
                voice.say(Command::Wake)
            ),
            Self::Incomplete { block, len } => format!(
                "#{block} reaches past the last memory; the memory holds {}. Get the block \
                 that is ready: {}",
                plural(len, "memory", "memories"),
                voice.say(Command::NextNap)
            ),
            Self::Saved { block } => format!(
                "#{block} already has a summary. Get the next block: {}",
                voice.say(Command::NextNap)
            ),
            Self::OutOfOrder { block } => format!(
                "#{block} has to wait for the blocks before it and its halves. Get the block \
                 that is ready: {}",
                voice.say(Command::NextNap)
            ),
        }
    }
}

/// Why a read or a write did not produce its reply: the memory refused, or the store failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error<E> {
    Refused(Refusal),
    Store(E),
}

impl<E> From<Refusal> for Error<E> {
    fn from(refusal: Refusal) -> Self {
        Self::Refused(refusal)
    }
}

/// `n` and the word for that many, like `1 memory` or `3 memories`.
pub fn plural(n: u64, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}
