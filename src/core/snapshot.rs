use std::convert::Infallible;

use super::tree::sizes;
use super::{Block, Date, Entry, Error, Memory, MemoryId, Refusal, pending, pending_count};

/// A consistent read of the memory: the log and the summaries saved so far.
///
/// Memories never change once written, and a block's summary never changes once saved, so
/// anything rendered as of `t` memories reads the same later.
pub trait Snapshot {
    type Error;

    /// How many memories the log holds.
    fn memory_count(&self) -> Result<u64, Self::Error>;

    /// The memory with this id. Callers ask only for ids below `memory_count`.
    fn memory(&self, id: MemoryId) -> Result<Memory, Self::Error>;

    /// The summary of `block`, if one was saved.
    fn summary(&self, block: Block) -> Result<Option<Entry>, Self::Error>;

    /// How many summaries of blocks of `size` exist. They are always blocks `0..n` of that size.
    fn level_len(&self, size: u64) -> Result<u64, Self::Error>;
}

/// The level lengths of every block size within the first `t` memories, by size.
fn levels<S: Snapshot>(snapshot: &S, t: u64) -> Result<impl Fn(u64) -> u64, S::Error> {
    let lens = sizes(t)
        .map(|size| snapshot.level_len(size))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(move |size: u64| lens[size.trailing_zeros() as usize - 1])
}

/// The next block to compress: the smallest, then oldest, with no summary yet.
pub fn next_nap<S: Snapshot>(snapshot: &S) -> Result<Option<Block>, S::Error> {
    let len = snapshot.memory_count()?;
    Ok(pending(len, levels(snapshot, len)?).next())
}

/// Every block [`admit`] accepts now, smallest first: at each size, the first block with no
/// summary, when all its memories exist and its halves have summaries.
///
/// Its first block is [`next_nap`]'s. Agents working in parallel take different ones.
pub fn ready<S: Snapshot>(snapshot: &S) -> Result<Vec<Block>, S::Error> {
    let len = snapshot.memory_count()?;
    let level_len = levels(snapshot, len)?;
    Ok(sizes(len)
        .filter_map(|size| {
            let index = level_len(size);
            let block = Block::new(index * size, size).expect("an aligned block");
            let halves = size == 2 || level_len(size / 2) >= 2 * index + 2;
            (block.end() <= len && halves).then_some(block)
        })
        .collect())
}

/// How many blocks have no summary yet.
pub(super) fn waiting<S: Snapshot>(snapshot: &S) -> Result<u64, S::Error> {
    let len = snapshot.memory_count()?;
    Ok(pending_count(len, levels(snapshot, len)?))
}

/// Accepts a summary of `block` only where it keeps the tree whole: every memory in the block
/// exists, the blocks before it at its size have summaries, and so do its halves.
///
/// A store calls this inside the transaction that saves the summary.
pub fn admit<S: Snapshot>(snapshot: &S, block: Block) -> Result<(), Error<S::Error>> {
    let len = snapshot.memory_count().map_err(Error::Store)?;
    if block.end() > len {
        return Err(Refusal::Incomplete { block, len }.into());
    }
    let have = snapshot.level_len(block.size()).map_err(Error::Store)?;
    if block.index() < have {
        return Err(Refusal::Saved { block }.into());
    }
    let halves = block.size() == 2
        || snapshot.level_len(block.size() / 2).map_err(Error::Store)? >= 2 * block.index() + 2;
    if block.index() > have || !halves {
        return Err(Refusal::OutOfOrder { block }.into());
    }
    Ok(())
}

/// A memory held in a `Vec`, for tests and as the reference for what a store keeps.
#[derive(Clone, Debug, Default)]
pub struct InMemory {
    memories: Vec<Memory>,
    /// Summaries by level: `levels[k]` holds blocks of size `2^(k+1)`, densely from index 0.
    levels: Vec<Vec<Entry>>,
}

impl InMemory {
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a memory and returns its id.
    pub fn note(&mut self, date: Date, text: Entry) -> MemoryId {
        let id = MemoryId(self.memories.len() as u64);
        self.memories.push(Memory { id, date, text });
        id
    }

    /// Saves the summary of `block`, if [`admit`] accepts it.
    pub fn save(&mut self, block: Block, text: Entry) -> Result<(), Refusal> {
        admit(self, block).map_err(|error| match error {
            Error::Refused(refusal) => refusal,
            Error::Store(never) => match never {},
        })?;
        let level = level(block.size());
        if self.levels.len() <= level {
            self.levels.resize_with(level + 1, Vec::new);
        }
        self.levels[level].push(text);
        Ok(())
    }
}

fn level(size: u64) -> usize {
    size.trailing_zeros() as usize - 1
}

impl Snapshot for InMemory {
    type Error = Infallible;

    fn memory_count(&self) -> Result<u64, Infallible> {
        Ok(self.memories.len() as u64)
    }

    fn memory(&self, id: MemoryId) -> Result<Memory, Infallible> {
        Ok(self.memories[id.0 as usize].clone())
    }

    fn summary(&self, block: Block) -> Result<Option<Entry>, Infallible> {
        let level = self.levels.get(level(block.size()));
        Ok(level
            .and_then(|level| level.get(block.index() as usize))
            .cloned())
    }

    fn level_len(&self, size: u64) -> Result<u64, Infallible> {
        Ok(self
            .levels
            .get(level(size))
            .map_or(0, |level| level.len() as u64))
    }
}
