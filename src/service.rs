//! Every operation on a bank, from parsed request to reply text. The HTTP server calls these
//! from blocking threads; one lock over the database and the leases makes each operation see
//! and leave a consistent bank.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::api::{self, BankName, Dump, DumpMemory, DumpSummary};
use crate::core::{
    self, Block, Command, Date, Entry, Knob, Knobs, Line, Memory, Part, Pattern, Recall, Refusal,
    Snapshot, View, Voice, pending, pending_count, plural, ready, sizes,
};
use crate::lease::Leases;
use crate::store::{Contents, Reader, Stamp, Store, Written};

#[derive(Clone, Debug)]
pub struct Caller {
    pub voice: Voice,
    pub source: String,
}

#[derive(Debug)]
pub enum Failure {
    /// No bank has the name. Only `create` makes one.
    Missing(String),
    /// The memory turned the request down; the text says what to do instead.
    Refused(String),
    Store(rusqlite::Error),
}

impl From<rusqlite::Error> for Failure {
    fn from(error: rusqlite::Error) -> Self {
        Self::Store(error)
    }
}

pub type Reply = Result<String, Failure>;

/// A bank at a glance.
#[derive(Clone, Debug)]
pub struct Overview {
    pub name: String,
    pub memories: u64,
    pub summaries: u64,
    /// Blocks with no summary yet.
    pub pending: u64,
    pub last: Option<Written>,
}

/// A line of the tree and who wrote it. A bare block has no writer.
#[derive(Clone, Debug)]
pub struct Shown {
    pub line: Line,
    pub written: Option<Written>,
}

/// One page of the log, newest first, out of every memory that matched.
#[derive(Clone, Debug)]
pub struct Log {
    pub rows: Vec<(Memory, Written)>,
    pub matches: u64,
    /// Every writer of the bank's memories, with how many each wrote.
    pub sources: Vec<(String, u64)>,
}

/// How far the summaries are behind the memories.
#[derive(Clone, Debug)]
pub struct Compression {
    pub levels: Vec<Level>,
    /// How many blocks have no summary yet.
    pub pending: u64,
    /// The first of those, smallest first, then oldest.
    pub first_pending: Vec<Block>,
    /// The blocks a summary is accepted for now that no agent holds: what a nap hands out next.
    pub ready: Vec<Block>,
    /// Blocks out with an agent, and how long until each lease ends.
    pub leases: Vec<(Block, Duration)>,
}

/// The summaries of one block size: how many are saved of how many the log fills.
#[derive(Clone, Copy, Debug)]
pub struct Level {
    pub size: u64,
    pub saved: u64,
    pub blocks: u64,
}

pub struct Service {
    state: Mutex<State>,
}

struct State {
    store: Store,
    leases: Leases,
}

impl Service {
    /// Serves the database at `path`, handing each compression to one agent for `lease`.
    pub fn open(path: &Path, lease: Duration) -> rusqlite::Result<Self> {
        Ok(Self {
            state: Mutex::new(State {
                store: Store::open(path)?,
                leases: Leases::new(lease),
            }),
        })
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Creates the bank if it is missing. The bool says whether this call created it. Either
    /// way the reply names the command that prints the instructions for an agent.
    pub fn create(&self, bank: &BankName, voice: &Voice) -> Result<(bool, String), Failure> {
        let mut state = self.lock();
        let bank = bank.as_str();
        let instructions = voice.say(Command::Instructions);
        let tell = format!(
            "Print the instructions for your agents' CLAUDE.md or AGENTS.md: {instructions}"
        );
        if state.store.create(bank)? {
            let note = voice.say(Command::Note);
            return Ok((
                true,
                format!("Created the memory {bank}. Save a memory: {note}\n\n{tell}"),
            ));
        }
        let len = state.store.read(bank).memory_count()?;
        let wake = voice.say(Command::Wake);
        let held = plural(len, "memory", "memories");
        Ok((
            false,
            format!("The memory {bank} exists and holds {held}. Read it: {wake}\n\n{tell}"),
        ))
    }

    /// `part` of the wake document at `mark`, or as the memory is now. The last part hands
    /// out a compression only when `compress`, so a caller that may not save summaries is never
    /// asked to write one.
    pub fn wake(
        &self,
        bank: &BankName,
        part: Part,
        mark: Option<u64>,
        voice: &Voice,
        compress: bool,
    ) -> Reply {
        let mut state = self.lock();
        let State { store, leases } = &mut *state;
        let (bank, knobs) = (bank.as_str(), knobs(store, bank.as_str(), voice)?);
        let now = store.read(bank);
        let then = match mark {
            Some(mark) => store
                .read_at(bank, mark)
                .map_err(|error| refused(error, voice))?,
            None => store.read(bank),
        };
        let prompt = || {
            if !compress {
                return Ok(None);
            }
            let block = leases.take(bank, &ready(&now)?, Instant::now());
            block
                .map(|block| view(&now, &knobs, voice).compression(block))
                .transpose()
        };
        view(&then, &knobs, voice)
            .wake(part, prompt)
            .map_err(|error| refused(error, voice))
    }

    pub fn note(&self, bank: &BankName, note: &api::Note, caller: &Caller) -> Reply {
        let mut state = self.lock();
        let State { store, leases } = &mut *state;
        let (bank, knobs) = (bank.as_str(), knobs(store, bank.as_str(), &caller.voice)?);
        let text = knobs.entry(&note.text).map_err(refuse)?;
        let date: Date = note.date.parse().map_err(refuse)?;
        let request = note.request.to_string();
        let (id, _) = store.note(bank, date, &text, &request, stamp(caller))?;
        let next = offer(store, leases, bank)?;
        Ok(view(&store.read(bank), &knobs, &caller.voice).noted(id, next)?)
    }

    /// The next compression no other agent holds, or that none is free.
    pub fn next_nap(&self, bank: &BankName, voice: &Voice) -> Reply {
        let mut state = self.lock();
        let State { store, leases } = &mut *state;
        let (bank, knobs) = (bank.as_str(), knobs(store, bank.as_str(), voice)?);
        let next = offer(store, leases, bank)?;
        Ok(view(&store.read(bank), &knobs, voice).nap(next)?)
    }

    pub fn nap(&self, bank: &BankName, nap: &api::Nap, caller: &Caller) -> Reply {
        let mut state = self.lock();
        let State { store, leases } = &mut *state;
        let voice = &caller.voice;
        let (bank, knobs) = (bank.as_str(), knobs(store, bank.as_str(), voice)?);
        let block: Block = nap.block.parse().map_err(refuse)?;
        let text = knobs.entry(&nap.text).map_err(refuse)?;
        store
            .save(bank, block, &text, stamp(caller))
            .map_err(|error| refused(error, voice))?;
        leases.release(bank, block);
        let next = offer(store, leases, bank)?;
        Ok(view(&store.read(bank), &knobs, voice).saved(block, next)?)
    }

    pub fn zoom(&self, bank: &BankName, block: &str, voice: &Voice) -> Reply {
        let state = self.lock();
        let (bank, knobs) = (bank.as_str(), knobs(&state.store, bank.as_str(), voice)?);
        let block: Block = block.parse().map_err(refuse)?;
        view(&state.store.read(bank), &knobs, voice)
            .zoom(block)
            .map_err(|error| refused(error, voice))
    }

    pub fn recall(&self, bank: &BankName, pattern: &str, voice: &Voice) -> Reply {
        let state = self.lock();
        let (bank, knobs) = (bank.as_str(), knobs(&state.store, bank.as_str(), voice)?);
        let mut recall = Recall::new(pattern.parse().map_err(refuse)?, &knobs);
        state.store.read(bank).each_memory(|memory| {
            recall.offer(&memory);
            Ok(())
        })?;
        Ok(recall.render(voice))
    }

    pub fn forget(&self, bank: &BankName, block: &str, voice: &Voice) -> Reply {
        let nap = voice.say(Command::NextNap);
        match self.forgotten(bank, block, voice)? {
            (block, 0) => Err(Failure::Refused(format!(
                "#{block} has no summary to forget. See what the memory holds: {}",
                voice.say(Command::Wake)
            ))),
            (block, 1) => Ok(format!(
                "Forgot the summary of #{block}. Write it again: {nap}"
            )),
            (block, gone) => Ok(format!(
                "Forgot the summary of #{block} and {} built on it or after it. Write \
                 them again: {nap}",
                plural(gone as u64 - 1, "summary", "summaries")
            )),
        }
    }

    /// Drops the summary of `block` and every one built on it or after it, and says how many
    /// went.
    pub fn forgotten(
        &self,
        bank: &BankName,
        block: &str,
        voice: &Voice,
    ) -> Result<(Block, usize), Failure> {
        let mut state = self.lock();
        let bank = bank.as_str();
        knobs(&state.store, bank, voice)?;
        let block: Block = block.parse().map_err(refuse)?;
        Ok((block, state.store.forget(bank, block)?))
    }

    /// Applies `settings`, all or none, and shows the knobs.
    pub fn config(&self, bank: &BankName, settings: &[String], voice: &Voice) -> Reply {
        let mut state = self.lock();
        let bank = bank.as_str();
        let mut knobs = knobs(&state.store, bank, voice)?;
        for setting in settings {
            knobs.apply(setting).map_err(refuse)?;
        }
        if !settings.is_empty() {
            state.store.set_knobs(bank, &knobs)?;
        }
        Ok(knobs.show())
    }

    /// Loads a whole bank into an empty one, keeping every id.
    pub fn import(&self, bank: &BankName, dump: &Dump, caller: &Caller) -> Reply {
        let mut state = self.lock();
        let bank = bank.as_str();
        knobs(&state.store, bank, &caller.voice)?;
        if !state.store.is_empty(bank)? {
            return Err(Failure::Refused(format!(
                "The memory {bank} is not empty; import goes only into a new memory. Create \
                 one under another name and import there."
            )));
        }
        let contents = contents(dump).map_err(Failure::Refused)?;
        state
            .store
            .import(bank, &contents, stamp(caller))
            .map_err(|error| match error {
                core::Error::Refused(refusal) => Failure::Refused(format!(
                    "Nothing was imported: the summary of #{} does not fit the tree its \
                     memories form.",
                    refused_block(refusal)
                )),
                core::Error::Store(error) => Failure::Store(error),
            })?;
        Ok(format!(
            "Imported {} and {} into {bank}. Read it: {}",
            plural(contents.memories.len() as u64, "memory", "memories"),
            plural(contents.summaries.len() as u64, "summary", "summaries"),
            caller.voice.say(Command::Wake)
        ))
    }

    pub fn export(&self, bank: &BankName, voice: &Voice) -> Result<Dump, Failure> {
        let state = self.lock();
        let bank = bank.as_str();
        let contents = state
            .store
            .export(bank, knobs(&state.store, bank, voice)?)?;
        Ok(Dump {
            knobs: contents.knobs,
            memories: contents
                .memories
                .into_iter()
                .map(|(date, text)| DumpMemory {
                    date: date.to_string(),
                    text: text.as_str().to_owned(),
                })
                .collect(),
            summaries: contents
                .summaries
                .into_iter()
                .map(|(block, text)| DumpSummary {
                    block: block.to_string(),
                    text: text.as_str().to_owned(),
                })
                .collect(),
        })
    }
}

/// What the dashboard reads. None of it writes or hands out a compression.
impl Service {
    pub fn overviews(&self) -> Result<Vec<Overview>, Failure> {
        let state = self.lock();
        let names = state.store.banks()?;
        names
            .into_iter()
            .map(|name| overview(&state.store, name))
            .collect()
    }

    pub fn overview(&self, bank: &BankName, voice: &Voice) -> Result<Overview, Failure> {
        let state = self.lock();
        knobs(&state.store, bank.as_str(), voice)?;
        overview(&state.store, bank.as_str().to_owned())
    }

    /// The lines of the wake document as the memory is now.
    pub fn tree(&self, bank: &BankName, voice: &Voice) -> Result<Vec<Shown>, Failure> {
        let state = self.lock();
        let (bank, knobs) = (bank.as_str(), knobs(&state.store, bank.as_str(), voice)?);
        let read = state.store.read(bank);
        let lines = view(&read, &knobs, voice).lines()?;
        shown(&read, lines)
    }

    /// `block`'s two halves, as zoom opens it.
    pub fn halves(
        &self,
        bank: &BankName,
        block: &str,
        voice: &Voice,
    ) -> Result<Vec<Shown>, Failure> {
        let state = self.lock();
        let (bank, knobs) = (bank.as_str(), knobs(&state.store, bank.as_str(), voice)?);
        let block: Block = block.parse().map_err(refuse)?;
        let read = state.store.read(bank);
        let lines = view(&read, &knobs, voice)
            .halves(block)
            .map_err(|error| refused(error, voice))?;
        shown(&read, lines)
    }

    /// The memories `pattern` matches and `source` wrote, newest first, from the `skip`th match
    /// on, `take` of them.
    pub fn log(
        &self,
        bank: &BankName,
        pattern: Option<&Pattern>,
        source: Option<&str>,
        (skip, take): (u64, usize),
        voice: &Voice,
    ) -> Result<Log, Failure> {
        let state = self.lock();
        knobs(&state.store, bank.as_str(), voice)?;
        let read = state.store.read(bank.as_str());
        let (mut rows, mut matches) = (Vec::new(), 0);
        read.each_written(source, |memory, written| {
            if pattern.is_none_or(|pattern| pattern.matches(&memory)) {
                if matches >= skip && rows.len() < take {
                    rows.push((memory, written));
                }
                matches += 1;
            }
            Ok(())
        })?;
        Ok(Log {
            rows,
            matches,
            sources: read.sources()?,
        })
    }

    /// The summaries saved at each size, the blocks still waiting and the leases out, with
    /// at most `shown` of the waiting blocks named.
    pub fn compression(
        &self,
        bank: &BankName,
        shown: usize,
        voice: &Voice,
    ) -> Result<Compression, Failure> {
        let state = self.lock();
        let bank = bank.as_str();
        knobs(&state.store, bank, voice)?;
        let read = state.store.read(bank);
        let len = read.memory_count()?;
        let levels = sizes(len)
            .map(|size| {
                Ok(Level {
                    size,
                    saved: read.level_len(size)?,
                    blocks: len / size,
                })
            })
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let saved = |size: u64| {
            levels
                .iter()
                .find(|level| level.size == size)
                .map_or(0, |level| level.saved)
        };
        let now = Instant::now();
        let live = state.leases.live(bank, now);
        let mut ready = ready(&read)?;
        ready.retain(|block| live.iter().all(|(leased, _)| leased != block));
        Ok(Compression {
            pending: pending_count(len, saved),
            first_pending: pending(len, saved).take(shown).collect(),
            ready,
            leases: live
                .into_iter()
                .map(|(block, until)| (block, until - now))
                .collect(),
            levels,
        })
    }

    /// The summaries forgetting `block` would drop, `block`'s own first.
    pub fn forgets(
        &self,
        bank: &BankName,
        block: &str,
        voice: &Voice,
    ) -> Result<Vec<Shown>, Failure> {
        let state = self.lock();
        let bank = bank.as_str();
        knobs(&state.store, bank, voice)?;
        let block: Block = block.parse().map_err(refuse)?;
        let read = state.store.read(bank);
        let lines = state
            .store
            .forgets(bank, block)?
            .into_iter()
            .map(|block| {
                let text = read.summary(block)?.expect("forgets lists saved summaries");
                Ok(Line::Summary(block, text))
            })
            .collect::<rusqlite::Result<Vec<_>>>()?;
        shown(&read, lines)
    }
}

fn overview(store: &Store, name: String) -> Result<Overview, Failure> {
    let read = store.read(&name);
    let (memories, summaries) = (read.memory_count()?, read.summary_count()?);
    let (pending, last) = (core::waiting(&read)?, read.last_written()?);
    Ok(Overview {
        name,
        memories,
        summaries,
        pending,
        last,
    })
}

fn shown(read: &Reader, lines: Vec<Line>) -> Result<Vec<Shown>, Failure> {
    lines
        .into_iter()
        .map(|line| {
            let written = match line {
                Line::Bare(_) => None,
                _ => read.written(line.span())?,
            };
            Ok(Shown { line, written })
        })
        .collect()
}

fn view<'a>(reader: &'a Reader<'a>, knobs: &'a Knobs, voice: &'a Voice) -> View<'a, Reader<'a>> {
    View {
        snapshot: reader,
        knobs,
        voice,
    }
}

fn knobs(store: &Store, bank: &str, voice: &Voice) -> Result<Knobs, Failure> {
    store.knobs(bank)?.ok_or_else(|| {
        Failure::Missing(format!(
            "No memory is named {bank}. If that is the name you meant, create it: {}",
            voice.say(Command::Init)
        ))
    })
}

fn offer(store: &Store, leases: &mut Leases, bank: &str) -> rusqlite::Result<Option<Block>> {
    Ok(leases.take(bank, &ready(&store.read(bank))?, Instant::now()))
}

fn stamp(caller: &Caller) -> Stamp<'_> {
    let at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis() as i64);
    Stamp {
        at,
        source: &caller.source,
    }
}

fn refuse(error: impl std::fmt::Display) -> Failure {
    Failure::Refused(error.to_string())
}

fn refused(error: core::Error<rusqlite::Error>, voice: &Voice) -> Failure {
    match error {
        core::Error::Refused(refusal) => Failure::Refused(refusal.render(voice)),
        core::Error::Store(error) => Failure::Store(error),
    }
}

fn refused_block(refusal: Refusal) -> Block {
    match refusal {
        Refusal::Incomplete { block, .. }
        | Refusal::Saved { block }
        | Refusal::OutOfOrder { block }
        | Refusal::Outside { block, .. } => block,
        Refusal::Future { .. } | Refusal::NoPart { .. } => {
            unreachable!("saving a summary refuses only for its block")
        }
    }
}

fn contents(dump: &Dump) -> Result<Contents, String> {
    let mut knobs = Knobs::default();
    for knob in Knob::ALL {
        knobs
            .set(knob, &dump.knobs.get(knob).to_string())
            .map_err(|error| error.to_string())?;
    }
    let memories = dump
        .memories
        .iter()
        .enumerate()
        .map(|(id, memory)| {
            let date = memory.date.parse::<Date>().map_err(|e| e.to_string());
            let text = Entry::stored(&memory.text).map_err(|e| e.to_string());
            Ok((date?, text?)).map_err(|error: String| format!("Memory #{id}: {error}"))
        })
        .collect::<Result<_, String>>()?;
    let summaries = dump
        .summaries
        .iter()
        .map(|summary| {
            let block = summary.block.parse::<Block>().map_err(|e| e.to_string());
            let text = Entry::stored(&summary.text).map_err(|e| e.to_string());
            Ok((block?, text?))
                .map_err(|error: String| format!("Summary {}: {error}", summary.block))
        })
        .collect::<Result<_, String>>()?;
    Ok(Contents {
        knobs,
        memories,
        summaries,
    })
}
