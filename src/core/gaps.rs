use super::tree::sizes;
use super::{Block, Snapshot};

/// How far the summaries of one block size go.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Level {
    /// Blocks `0..written` of the size have had a summary, or were passed over.
    pub written: u64,
    /// The positions below `written` that hold no summary now, in order.
    pub missing: Vec<u64>,
}

impl Level {
    pub fn has(&self, index: u64) -> bool {
        index < self.written && self.missing.binary_search(&index).is_err()
    }
}

/// Which blocks of the first `len` memories have no summary.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gaps {
    len: u64,
    /// By size: 2, 4, 8 and up to `len`.
    levels: Vec<Level>,
}

impl Gaps {
    pub fn new<E>(len: u64, level: impl FnMut(u64) -> Result<Level, E>) -> Result<Self, E> {
        Ok(Self {
            len,
            levels: sizes(len).map(level).collect::<Result<_, _>>()?,
        })
    }

    pub fn read<S: Snapshot>(snapshot: &S) -> Result<Self, S::Error> {
        Self::new(snapshot.memory_count()?, |size| snapshot.level(size))
    }

    /// Every block with no summary, smallest first, then oldest.
    pub fn pending(&self) -> impl Iterator<Item = Block> {
        self.sized().flat_map(|(size, level)| {
            let never = level.written..self.len / size;
            level
                .missing
                .iter()
                .copied()
                .chain(never)
                .map(move |index| block(size, index))
        })
    }

    pub fn count(&self) -> u64 {
        self.sized()
            .map(|(size, level)| {
                level.missing.len() as u64 + (self.len / size).saturating_sub(level.written)
            })
            .sum()
    }

    /// Every block whose summary can be written now, smallest first, then oldest: those in
    /// [`Gaps::pending`] whose halves are memories or have summaries. The first is always the
    /// first pending one, and agents working in parallel take different ones.
    pub fn ready(&self) -> impl Iterator<Item = Block> {
        let halves = std::iter::once(None).chain(self.levels.iter().map(Some));
        self.sized().zip(halves).flat_map(|((size, level), below)| {
            let end = below.map_or(self.len / size, |below| below.written / 2);
            level
                .missing
                .iter()
                .copied()
                .chain(level.written..end)
                .filter(move |index| {
                    below.is_none_or(|below| below.has(2 * index) && below.has(2 * index + 1))
                })
                .map(move |index| block(size, index))
        })
    }

    fn sized(&self) -> impl Iterator<Item = (u64, &Level)> {
        sizes(self.len).zip(&self.levels)
    }
}

fn block(size: u64, index: u64) -> Block {
    Block::new(index * size, size).expect("an aligned block")
}
