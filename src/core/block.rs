use std::fmt;
use std::str::FromStr;

use super::MemoryId;

/// An aligned power-of-two run of memories, at least two long: the unit one summary compresses.
///
/// Blocks form a binary tree over the log. Block `[lo, lo + size)` compresses its two halves,
/// and a half of size 1 is a single memory. Written as the inclusive range `lo-hi`, and read
/// with or without the `#` replies put before it.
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

    pub fn lo(self) -> u64 {
        self.lo
    }

    pub fn size(self) -> u64 {
        self.size
    }

    pub fn end(self) -> u64 {
        self.lo + self.size
    }

    /// The block's position among the blocks of its size: `lo / size`.
    pub fn index(self) -> u64 {
        self.lo / self.size
    }

    /// The two halves of an aligned block are aligned, so they are built here unchecked.
    pub fn halves(self) -> [Span; 2] {
        let size = self.size / 2;
        [self.lo, self.lo + size].map(|lo| match size {
            1 => Span::Memory(MemoryId(lo)),
            _ => Span::Block(Self { lo, size }),
        })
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
        let (lo, hi) = s
            .strip_prefix('#')
            .unwrap_or(s)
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

fn number(digits: &str) -> Option<u64> {
    let plain = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    plain.then(|| digits.parse().ok()).flatten()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BlockError {
    Malformed,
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
    /// The span `[lo, lo + size)`: a single memory when `size` is 1, otherwise a block, if it
    /// is one.
    pub(super) fn new(lo: u64, size: u64) -> Result<Self, BlockError> {
        match size {
            1 => Ok(Self::Memory(MemoryId(lo))),
            _ => Block::new(lo, size).map(Self::Block),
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

/// Any run of memories to look at, aligned or not: `16-31`, `2330-2341`, or one memory, `2341`.
/// It reads with or without a `#` before each number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    lo: u64,
    hi: u64,
}

impl Range {
    pub fn lo(self) -> u64 {
        self.lo
    }

    /// The memory after the last one.
    pub fn end(self) -> u64 {
        self.hi + 1
    }

    /// The memory this names, if it names one.
    pub fn single(self) -> Option<MemoryId> {
        (self.lo == self.hi).then_some(MemoryId(self.lo))
    }
}

impl From<Block> for Range {
    fn from(block: Block) -> Self {
        Self {
            lo: block.lo,
            hi: block.end() - 1,
        }
    }
}

impl fmt::Display for Range {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.single() {
            Some(id) => id.fmt(f),
            None => write!(f, "{}-{}", self.lo, self.hi),
        }
    }
}

impl FromStr for Range {
    type Err = RangeError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let id = |s: &str| number(s.strip_prefix('#').unwrap_or(s));
        let ends = match s.split_once("..").or_else(|| s.split_once('-')) {
            Some((lo, hi)) => id(lo).zip(id(hi)),
            None => id(s).map(|id| (id, id)),
        };
        ends.filter(|&(lo, hi)| lo <= hi && hi < u64::MAX)
            .map(|(lo, hi)| Self { lo, hi })
            .ok_or(RangeError)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RangeError;

impl fmt::Display for RangeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "Name a block the memory prints, like 16-31, a run of memories, like 2330-2341, or \
             one memory, like 2341.",
        )
    }
}

impl std::error::Error for RangeError {}
