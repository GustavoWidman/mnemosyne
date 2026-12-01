use std::fmt::Write;

use super::refusal::plural;
use super::snapshot::waiting;
use super::{
    Block, Command, Entry, Error, Knobs, Memory, MemoryId, Refusal, Snapshot, Span, Voice, cover,
    paginate,
};

/// The largest block whose compression prompt lists its memories. A larger block lists the
/// lines of its two halves.
const LARGEST_BLOCK_FROM_MEMORIES: u64 = 16;

/// Which of the wake document to print.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// One part, numbered from 1.
    Number(usize),
    /// Every part, in one reply.
    All,
}

/// One line of the tree as a reply shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Memory(Memory),
    Summary(Block, Entry),
    /// A block with no summary yet. Only opening a block shows one: wake prints such a block as
    /// its halves.
    Bare(Block),
}

impl Line {
    pub fn span(&self) -> Span {
        match self {
            Self::Memory(memory) => Span::Memory(memory.id),
            Self::Summary(block, _) | Self::Bare(block) => Span::Block(*block),
        }
    }

    pub fn render(&self, voice: &Voice) -> String {
        match self {
            Self::Memory(memory) => memory.to_string(),
            Self::Summary(block, text) => format!("#{block} {text}"),
            Self::Bare(block) => format!(
                "#{block} has no summary yet. Open it: {}",
                voice.say(Command::Zoom(*block))
            ),
        }
    }
}

/// Renders every reply a reader sees, from one snapshot, in one voice.
pub struct View<'a, S> {
    pub snapshot: &'a S,
    pub knobs: &'a Knobs,
    pub voice: &'a Voice,
}

impl<S: Snapshot> View<'_, S> {
    /// `part` of the wake document at the snapshot's mark. Each numbered part but the last
    /// names that mark, so a reader gets every part from the same snapshot; [`Part::All`] prints
    /// the parts in one reply, with no line between them.
    ///
    /// A block with no summary yet prints as its two halves, recursively, so wake always
    /// answers. After the last part comes the compression prompt `next` returns, if any. It is
    /// called only for the last part, so a store can render it from the current memory and
    /// hand out work only to a reader who finished.
    pub fn wake(
        &self,
        part: Part,
        next: impl FnOnce() -> Result<Option<String>, S::Error>,
    ) -> Result<String, Error<S::Error>> {
        let len = self.snapshot.memory_count().map_err(Error::Store)?;
        if len == 0 {
            if let Part::Number(part) = part
                && part != 1
            {
                return Err(Refusal::NoPart { part, parts: 1 }.into());
            }
            return Ok(format!(
                "The memory is empty. Save the first memory: {}",
                self.voice.say(Command::Note)
            ));
        }
        let lines = self.render(&self.lines().map_err(Error::Store)?);
        let mut out = String::new();
        let part = match part {
            Part::All => {
                for line in &lines {
                    writeln!(out, "{line}").unwrap();
                }
                return self.end(out, next);
            }
            Part::Number(part) => part,
        };
        let parts = paginate(&lines, self.knobs.part_bytes, self.knobs.part_lines);
        let count = parts.len();
        let page = part
            .checked_sub(1)
            .and_then(|i| parts.get(i))
            .ok_or(Refusal::NoPart { part, parts: count })?;

        if count > 1 {
            let memories = plural(len, "memory", "memories");
            writeln!(
                out,
                "Memory as of {memories}, part {part} of {count}, oldest first."
            )
            .unwrap();
        }
        for line in *page {
            writeln!(out, "{line}").unwrap();
        }
        if part == count {
            return self.end(out, next);
        }
        let mark = self.snapshot.mark().map_err(Error::Store)?;
        let next_part = Command::WakePart {
            part: part + 1,
            mark,
        };
        write!(
            out,
            "Part {part} of {count} ends here. Read on: {}",
            self.voice.say(next_part)
        )
        .unwrap();
        Ok(out)
    }

    fn end(
        &self,
        mut out: String,
        next: impl FnOnce() -> Result<Option<String>, S::Error>,
    ) -> Result<String, Error<S::Error>> {
        out.push_str("End of memory.");
        if let Some(prompt) = next().map_err(Error::Store)? {
            write!(out, "\n\n{prompt}").unwrap();
        }
        Ok(out)
    }

    /// The lines of the wake document at the snapshot's mark, oldest first: the spans [`cover`]
    /// picks, each block with no summary printed as its halves.
    pub fn lines(&self) -> Result<Vec<Line>, S::Error> {
        let len = self.snapshot.memory_count()?;
        let mut lines = Vec::new();
        for span in cover(len, self.knobs.wake_lines) {
            self.expand(span, &mut lines)?;
        }
        Ok(lines)
    }

    /// `block`'s two halves, each a summary, a single memory or a bare block. Halves past the
    /// last memory are left out.
    pub fn halves(&self, block: Block) -> Result<Vec<Line>, Error<S::Error>> {
        let len = self.snapshot.memory_count().map_err(Error::Store)?;
        if block.lo() >= len {
            return Err(Refusal::Outside { block, len }.into());
        }
        block
            .halves()
            .into_iter()
            .filter(|half| half.lo() < len)
            .map(|half| {
                Ok(match half {
                    Span::Memory(id) => Line::Memory(self.snapshot.memory(id)?),
                    Span::Block(half) => match self.snapshot.summary(half)? {
                        Some(text) => Line::Summary(half, text),
                        None => Line::Bare(half),
                    },
                })
            })
            .collect::<Result<_, _>>()
            .map_err(Error::Store)
    }

    /// The prompt that asks the reader to compress `block` into one summary.
    pub fn compression(&self, block: Block) -> Result<String, S::Error> {
        let mut lines = Vec::new();
        if block.size() <= LARGEST_BLOCK_FROM_MEMORIES {
            for id in block.lo()..block.end() {
                lines.push(Line::Memory(self.snapshot.memory(MemoryId(id))?));
            }
        } else {
            for half in block.halves() {
                self.expand(half, &mut lines)?;
            }
        }
        let mut out = format!(
            "Compress #{block} into one line of at most {} bytes. Keep the decisions, facts and \
             lessons that still matter, leave out the rest, and add nothing that is not below.\n\n",
            self.knobs.entry_bytes
        );
        for line in self.render(&lines) {
            writeln!(out, "  {line}").unwrap();
        }
        let others = waiting(self.snapshot)?.saturating_sub(1);
        if others > 0 {
            let wait = plural(others, "compression waits", "compressions wait");
            write!(out, "\n{wait} after this one.").unwrap();
        }
        write!(out, "\nSave it: {}", self.voice.say(Command::Nap(block))).unwrap();
        Ok(out)
    }

    /// The reply to a request for work: the compression prompt for `next`, or that none waits.
    pub fn nap(&self, next: Option<Block>) -> Result<String, S::Error> {
        match next {
            Some(block) => self.compression(block),
            None => Ok("Nothing left to compress.".to_owned()),
        }
    }

    /// The reply to a saved memory, followed by the compression prompt for `next`, if given.
    pub fn noted(&self, id: MemoryId, next: Option<Block>) -> Result<String, S::Error> {
        let mut out = format!("Saved as #{id}.");
        if let Some(block) = next {
            write!(out, "\n\n{}", self.compression(block)?).unwrap();
        }
        Ok(out)
    }

    /// The reply to a saved summary, followed by the next compression prompt or that none waits.
    pub fn saved(&self, block: Block, next: Option<Block>) -> Result<String, S::Error> {
        Ok(format!(
            "Saved the summary of #{block}.\n\n{}",
            self.nap(next)?
        ))
    }

    /// `block` opened into its two halves: each a summary, a single memory, or a line saying it
    /// has no summary yet. Halves past the last memory are left out.
    pub fn zoom(&self, block: Block) -> Result<String, Error<S::Error>> {
        Ok(self.render(&self.halves(block)?).join("\n"))
    }

    fn render(&self, lines: &[Line]) -> Vec<String> {
        lines.iter().map(|line| line.render(self.voice)).collect()
    }

    fn expand(&self, span: Span, lines: &mut Vec<Line>) -> Result<(), S::Error> {
        match span {
            Span::Memory(id) => lines.push(Line::Memory(self.snapshot.memory(id)?)),
            Span::Block(block) => match self.snapshot.summary(block)? {
                Some(text) => lines.push(Line::Summary(block, text)),
                None => {
                    for half in block.halves() {
                        self.expand(half, lines)?;
                    }
                }
            },
        }
        Ok(())
    }
}
