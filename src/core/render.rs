use std::fmt::Write;

use super::refusal::plural;
use super::{
    Block, Command, Entry, Error, Gaps, Knobs, Memory, MemoryId, Newest, Origin, Range, Refusal,
    Snapshot, Span, Voice, cover, paginate, split,
};

/// The largest block whose compression prompt lists its memories. A larger block lists the
/// lines of its two halves.
const LARGEST_BLOCK_FROM_MEMORIES: u64 = 16;

/// Into how many lines a zoom opens a range, at most.
const ZOOM_LINES: usize = 16;

/// Which of the wake document to print.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// One part, numbered from 1.
    Number(usize),
    /// Every part, in one reply.
    All,
    /// The whole document in one reply of about this many bytes, coarser where it has to be.
    Fit(usize),
}

/// What comes with the end of the wake document.
#[derive(Clone, Debug, Default)]
pub struct Ending {
    /// The reader's project and its newest memories, oldest first. The reply prints those the
    /// document folds into summaries.
    pub project: Option<(String, Vec<Memory>)>,
    /// The next compression.
    pub prompt: Option<String>,
}

/// One line of the tree as a reply shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line {
    Memory(Memory),
    Summary(Block, Entry),
    /// A block with no summary yet. Only zoom shows one: wake prints such a block as its halves.
    Bare(Block),
}

impl Line {
    fn render(&self, voice: &Voice) -> String {
        match self {
            Self::Memory(memory) => memory.to_string(),
            Self::Summary(block, text) => format!("#{block} {text}"),
            Self::Bare(block) => format!(
                "#{block} has no summary yet. Open it: {}",
                voice.say(Command::Zoom((*block).into()))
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
    /// answers. `ending` is called only for a reply that ends the document, so a store can hand
    /// out work only to a reader who finished.
    pub fn wake(
        &self,
        part: Part,
        ending: impl FnOnce() -> Result<Ending, S::Error>,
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
        let number = match part {
            Part::Number(number) => number,
            Part::All => {
                let lines = self.lines(self.knobs.wake_lines).map_err(Error::Store)?;
                let ending = ending().map_err(Error::Store)?;
                return Ok(self.end(String::new(), &lines, &lines, ending));
            }
            Part::Fit(bytes) => {
                let ending = ending().map_err(Error::Store)?;
                let spare =
                    bytes.saturating_sub(self.end(String::new(), &[], &[], ending.clone()).len());
                let lines = self.fit(spare).map_err(Error::Store)?;
                return Ok(self.end(String::new(), &lines, &lines, ending));
            }
        };
        let lines = self.lines(self.knobs.wake_lines).map_err(Error::Store)?;
        let texts = self.render(&lines);
        let parts = paginate(&texts, self.knobs.part_bytes, self.knobs.part_lines);
        let count = parts.len();
        let page = number
            .checked_sub(1)
            .and_then(|i| parts.get(i))
            .ok_or(Refusal::NoPart {
                part: number,
                parts: count,
            })?;

        let mut out = String::new();
        if count > 1 {
            let memories = plural(len, "memory", "memories");
            writeln!(
                out,
                "Memory as of {memories}, part {number} of {count}, oldest first."
            )
            .unwrap();
        }
        if number == count {
            let ending = ending().map_err(Error::Store)?;
            let page = &lines[lines.len() - page.len()..];
            return Ok(self.end(out, page, &lines, ending));
        }
        for line in *page {
            writeln!(out, "{line}").unwrap();
        }
        let mark = self.snapshot.mark().map_err(Error::Store)?;
        let next = Command::WakePart {
            part: number + 1,
            mark,
        };
        write!(
            out,
            "Part {number} of {count} ends here. Read on: {}",
            self.voice.say(next)
        )
        .unwrap();
        Ok(out)
    }

    /// The last `page` of a document of `lines`, and what ends it.
    fn end(&self, mut out: String, page: &[Line], lines: &[Line], ending: Ending) -> String {
        for line in page {
            writeln!(out, "{}", line.render(self.voice)).unwrap();
        }
        if let Some((project, memories)) = ending.project {
            let folded: Vec<&Memory> = memories
                .iter()
                .filter(|memory| {
                    let whole = |line: &Line| matches!(line, Line::Memory(m) if m.id == memory.id);
                    !lines.iter().any(whole)
                })
                .collect();
            if !folded.is_empty() {
                writeln!(
                    out,
                    "\nThe latest in {project} that the summaries above fold:"
                )
                .unwrap();
                for memory in folded {
                    writeln!(out, "{memory}").unwrap();
                }
            }
        }
        out.push_str("End of memory.");
        if let Some(prompt) = ending.prompt {
            write!(out, "\n\n{prompt}").unwrap();
        }
        out
    }

    /// The wake document in about `budget` lines, oldest first: the spans [`cover`] picks, each
    /// block with no summary printed as its halves.
    fn lines(&self, budget: usize) -> Result<Vec<Line>, S::Error> {
        let len = self.snapshot.memory_count()?;
        let mut lines = Vec::new();
        for span in cover(len, budget) {
            self.expand(span, &mut lines)?;
        }
        Ok(lines)
    }

    /// The most detailed document that prints in `bytes`, up to the usual number of lines.
    fn fit(&self, bytes: usize) -> Result<Vec<Line>, S::Error> {
        let size = |lines: &[Line]| -> usize {
            let sizes = lines.iter().map(|line| line.render(self.voice).len() + 1);
            sizes.sum()
        };
        let (mut low, mut high) = (1, self.knobs.wake_lines);
        while low < high {
            let budget = (low + high).div_ceil(2);
            if size(&self.lines(budget)?) <= bytes {
                low = budget;
            } else {
                high = budget - 1;
            }
        }
        self.lines(low)
    }

    /// `range` opened into at most [`ZOOM_LINES`] pieces of even size: memories, summaries, or
    /// lines saying a block has no summary yet. One memory opens as the block of
    /// [`ZOOM_LINES`] around it. What lies past the last memory is left out.
    pub fn zoom(&self, range: Range) -> Result<String, Error<S::Error>> {
        let len = self.snapshot.memory_count().map_err(Error::Store)?;
        if range.lo() >= len {
            return Err(Refusal::Outside { range, len }.into());
        }
        let around = ZOOM_LINES as u64;
        let (lo, end) = match range.single() {
            Some(MemoryId(id)) => (id / around * around, (id / around + 1) * around),
            None => (range.lo(), range.end()),
        };
        let lines = split(lo, end.min(len), ZOOM_LINES)
            .into_iter()
            .map(|span| match span {
                Span::Memory(id) => self.snapshot.memory(id).map(Line::Memory),
                Span::Block(block) => Ok(match self.snapshot.summary(block)? {
                    Some(text) => Line::Summary(block, text),
                    None => Line::Bare(block),
                }),
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(Error::Store)?;
        Ok(self.render(&lines).join("\n"))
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
        let others = Gaps::read(self.snapshot)?.count().saturating_sub(1);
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

    /// The reply to `count` saved memories from `first` on, followed by the `news` others wrote
    /// meanwhile and the compression prompt for `next`, where there are any.
    pub fn noted(
        &self,
        first: MemoryId,
        count: u64,
        news: Option<String>,
        next: Option<Block>,
    ) -> Result<String, S::Error> {
        let last = first.0 + count - 1;
        let mut out = match count {
            1 => format!("Saved as #{first}."),
            2 => format!("Saved as #{first} and #{last}."),
            _ => format!("Saved as #{first} to #{last}."),
        };
        if let Some(news) = news {
            write!(out, "\n\n{news}").unwrap();
        }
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

/// Memories and who wrote them, oldest first, under a line per writer: the newest that fit
/// `knobs`' part.
pub fn attributed(memories: &[(Origin, Memory)], knobs: &Knobs) -> (String, usize) {
    let mut newest = Newest::new(knobs.part_lines, knobs.part_bytes);
    for (_, memory) in memories {
        newest.push(memory.to_string());
    }
    let shown = newest.len();
    let mut out = String::new();
    let mut writer = None;
    for ((origin, _), line) in memories[memories.len() - shown..]
        .iter()
        .zip(newest.lines())
    {
        if writer != Some(origin) {
            writeln!(out, "{origin}:").unwrap();
            writer = Some(origin);
        }
        writeln!(out, "{line}").unwrap();
    }
    (out, shown)
}
