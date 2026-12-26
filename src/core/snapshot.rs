use std::convert::Infallible;

use super::{Block, Date, Entry, Error, Level, Memory, MemoryId, Refusal};

/// A consistent read of the memory at a mark: the memories and summaries written up to it.
///
/// Every memory and summary written to a memory takes the next mark, so the memories within a
/// mark are always its first ones. Memories never change once written, and a summary changes
/// only when `forget` drops it, so anything rendered at a mark reads the same later unless a
/// summary it read is forgotten.
pub trait Snapshot {
    type Error;

    /// The mark this read is at.
    fn mark(&self) -> Result<u64, Self::Error>;

    fn memory_count(&self) -> Result<u64, Self::Error>;

    /// The memory with this id. Callers ask only for ids below `memory_count`.
    fn memory(&self, id: MemoryId) -> Result<Memory, Self::Error>;

    fn summary(&self, block: Block) -> Result<Option<Entry>, Self::Error>;

    /// Which blocks of `size` have summaries.
    fn level(&self, size: u64) -> Result<Level, Self::Error>;
}

/// Accepts a summary of `block` only where there is something to summarize: every memory in the
/// block exists, its halves have summaries, and it has none itself.
pub fn admit<S: Snapshot>(snapshot: &S, block: Block) -> Result<(), Error<S::Error>> {
    let len = snapshot.memory_count().map_err(Error::Store)?;
    if block.end() > len {
        return Err(Refusal::Incomplete { block, len }.into());
    }
    let level = snapshot.level(block.size()).map_err(Error::Store)?;
    if level.has(block.index()) {
        return Err(Refusal::Saved { block }.into());
    }
    if block.size() > 2 {
        let halves = snapshot.level(block.size() / 2).map_err(Error::Store)?;
        let first = 2 * block.index();
        if !halves.has(first) || !halves.has(first + 1) {
            return Err(Refusal::Early { block }.into());
        }
    }
    Ok(())
}

/// A memory held in a `Vec`, for tests and as the reference for what a store keeps.
#[derive(Clone, Debug, Default)]
pub struct InMemory {
    memories: Vec<Memory>,
    /// By size, then by position.
    levels: Vec<Vec<Option<Entry>>>,
    mark: u64,
}

impl InMemory {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn note(&mut self, date: Date, text: Entry) -> MemoryId {
        let id = MemoryId(self.memories.len() as u64);
        self.memories.push(Memory { id, date, text });
        self.mark += 1;
        id
    }

    /// Saves the summary of `block`, if [`admit`] accepts it.
    pub fn save(&mut self, block: Block, text: Entry) -> Result<(), Refusal> {
        admit(self, block).map_err(|error| match error {
            Error::Refused(refusal) => refusal,
            Error::Store(never) => match never {},
        })?;
        let (level, index) = (level(block.size()), block.index() as usize);
        if self.levels.len() <= level {
            self.levels.resize_with(level + 1, Vec::new);
        }
        let level = &mut self.levels[level];
        if level.len() <= index {
            level.resize(index + 1, None);
        }
        level[index] = Some(text);
        self.mark += 1;
        Ok(())
    }

    /// Drops the summary of `block` and of every block that covers it.
    pub fn forget(&mut self, block: Block) {
        let first = level(block.size());
        for (above, level) in self.levels.iter_mut().skip(first).enumerate() {
            if let Some(summary) = level.get_mut(block.index() as usize >> above) {
                *summary = None;
            }
        }
        self.mark += 1;
    }
}

fn level(size: u64) -> usize {
    size.trailing_zeros() as usize - 1
}

impl Snapshot for InMemory {
    type Error = Infallible;

    fn mark(&self) -> Result<u64, Infallible> {
        Ok(self.mark)
    }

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
            .cloned()
            .flatten())
    }

    fn level(&self, size: u64) -> Result<Level, Infallible> {
        let Some(level) = self.levels.get(level(size)) else {
            return Ok(Level::default());
        };
        Ok(Level {
            written: level.len() as u64,
            missing: (0..)
                .zip(level)
                .filter_map(|(index, summary)| summary.is_none().then_some(index))
                .collect(),
        })
    }
}
