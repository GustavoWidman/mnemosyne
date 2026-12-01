use std::fmt;
use std::str::FromStr;

use super::MemoryId;

/// An aligned power-of-two run of memories, at least two long: the unit one summary compresses.
///
/// Blocks form a binary tree over the log. Block `[lo, lo + size)` compresses its two halves,
/// and a half of size 1 is a single memory. Written as the inclusive range `lo-hi`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Block {
    lo: u64,
    size: u64,
}

impl Block {
    pub fn new(lo: u64, size: u64) -> Result<Self, BlockError> {
        let aligned = size >= 2 && size.is_power_of_two() && lo.is_multiple_of(size);
        if !aligned || lo.checked_add(size).is_none() {
            return Err(BlockError::NotABlock);
        }
        Ok(Self { lo, size })
    }

    /// The first memory in the block.
    pub fn lo(self) -> u64 {
        self.lo
    }

    /// How many memories the block spans.
    pub fn size(self) -> u64 {
        self.size
    }

    /// One past the last memory in the block.
    pub fn end(self) -> u64 {
        self.lo + self.size
    }

    /// The block's position among the blocks of its size: `lo / size`.
    pub fn index(self) -> u64 {
        self.lo / self.size
    }

    /// The two spans this block compresses.
    pub fn halves(self) -> [Span; 2] {
        let half = self.size / 2;
        [Span::new(self.lo, half), Span::new(self.lo + half, half)]
    }
}

impl fmt::Display for Block {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{}", self.lo, self.end() - 1)
    }
}

impl FromStr for Block {
    type Err = BlockError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let number = |part: &str| {
            let digits = !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| part.parse::<u64>().ok()).flatten()
        };
        let (lo, hi) = s
            .split_once('-')
            .and_then(|(lo, hi)| Some((number(lo)?, number(hi)?)))
            .ok_or(BlockError::Malformed)?;
        let size = hi
            .checked_sub(lo)
            .and_then(|span| span.checked_add(1))
            .ok_or(BlockError::NotABlock)?;
        Self::new(lo, size)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockError {
    /// Not two numbers joined by a dash.
    Malformed,
    /// A range, but not an aligned power-of-two one of at least two memories.
    NotABlock,
}

impl fmt::Display for BlockError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Malformed => "A block is written as two numbers joined by a dash, like 16-31.",
            Self::NotABlock => {
                "That range is not a block. A block spans 2, 4, 8 or more memories and starts \
                 at a multiple of its size, like 16-31. Copy the id from a reply."
            }
        })
    }
}

impl std::error::Error for BlockError {}

/// One line of the tree as a reply prints it: a single memory, or a block's summary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Span {
    Memory(MemoryId),
    Block(Block),
}

impl Span {
    /// The span of `size` memories from `lo`. Callers pass an aligned power of two.
    pub(super) fn new(lo: u64, size: u64) -> Self {
        if size == 1 {
            Self::Memory(MemoryId(lo))
        } else {
            Self::Block(Block { lo, size })
        }
    }

    pub fn lo(self) -> u64 {
        match self {
            Self::Memory(id) => id.0,
            Self::Block(block) => block.lo,
        }
    }

    pub fn size(self) -> u64 {
        match self {
            Self::Memory(_) => 1,
            Self::Block(block) => block.size,
        }
    }
}
