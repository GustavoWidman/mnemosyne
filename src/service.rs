//! Every operation on a bank, from parsed request to reply text. The HTTP server calls these
//! from blocking threads; one lock over the database, the leases and the sessions makes each
//! operation see and leave a consistent bank.

use std::fmt::Write;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tokio::sync::watch;

use crate::api::{self, BankName, BankRow, OriginRow, Rows, Search};
use crate::clock;
use crate::core::{
    self, Block, Command, Date, Ending, Entry, Gaps, Knob, Knobs, Origin, Part, Query, Range,
    Recall, Snapshot, View, Voice, attributed, plural,
};
use crate::lease::Leases;
use crate::sessions::Sessions;
use crate::store::{Bank, Reader, Stamp, Store};

/// How many of the newest memories of the reader's project end a wake, those the document
/// already prints included.
const PROJECT_MEMORIES: usize = 12;

/// How many memories of others a note's reply shows, at most.
const TOLD: usize = 5;

/// How many memories `news` shows a reader the server knows nothing about.
const UNKNOWN_READER: usize = 10;

/// How long after its last request a session counts as active.
const ACTIVE: Duration = Duration::from_secs(15 * 60);

/// Who asks, and how to phrase the reply.
#[derive(Clone, Debug)]
pub struct Caller {
    pub voice: Voice,
    pub origin: Origin,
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

pub struct Service {
    state: Mutex<State>,
    /// Sent to on every write. It holds whether the server is stopping.
    changes: watch::Sender<bool>,
}

struct State {
    store: Store,
    leases: Leases,
    sessions: Sessions,
}

impl Service {
    /// Serves the database at `path`, handing each compression to one agent for `lease`.
    pub fn open(path: &Path, lease: Duration) -> rusqlite::Result<Self> {
        Ok(Self {
            state: Mutex::new(State {
                store: Store::open(path)?,
                leases: Leases::new(lease),
                sessions: Sessions::default(),
            }),
            changes: watch::Sender::new(false),
        })
    }

    /// Notices every write to any bank, and turns true once the server is stopping.
    pub fn changes(&self) -> watch::Receiver<bool> {
        self.changes.subscribe()
    }

    fn changed(&self) {
        self.changes.send_modify(|_| ());
    }

    /// Ends every live stream, which would otherwise keep a stopping server waiting.
    pub fn close(&self) {
        self.changes.send_replace(true);
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Creates the bank if it is missing. The bool says whether this call created it. Either
    /// way the reply names the command that prints the instructions for an agent.
    pub fn create(&self, name: &BankName, voice: &Voice) -> Result<(bool, String), Failure> {
        let mut state = self.lock();
        let created = state.store.create(name.as_str(), clock::now())?;
        self.changed();
        let instructions = voice.say(Command::Instructions);
        let tell = format!(
            "Print the instructions for your agents' CLAUDE.md or AGENTS.md: {instructions}"
        );
        if created {
            let note = voice.say(Command::Note);
            return Ok((
                true,
                format!("Created the memory {name}. Save a memory: {note}\n\n{tell}"),
            ));
        }
        let bank = state.bank(name, voice)?;
        let held = plural(
            state.store.read(&bank).memory_count()?,
            "memory",
            "memories",
        );
        let wake = voice.say(Command::Wake);
        Ok((
            false,
            format!("The memory {name} exists and holds {held}. Read it: {wake}\n\n{tell}"),
        ))
    }

    /// `part` of the wake document at `mark`, or as the memory is now. What ends the document
    /// carries a compression only when `compress`, so a caller that may not save summaries is
    /// never asked to write one.
    pub fn wake(
        &self,
        name: &BankName,
        part: Part,
        mark: Option<u64>,
        caller: &Caller,
        compress: bool,
    ) -> Reply {
        let mut state = self.lock();
        let bank = state.bank(name, &caller.voice)?;
        let State {
            store,
            leases,
            sessions,
        } = &mut *state;
        let refused = |error| refused(error, &caller.voice);
        let now = store.read(&bank);
        let then = match mark {
            Some(mark) => store.read_at(&bank, mark).map_err(refused)?,
            None => store.read(&bank),
        };
        let project = &caller.origin.project;
        let compress = compress && !matches!(part, Part::Fit(_));
        let len = then.memory_count()?;
        let ending = || {
            sessions.saw(&bank.name, &caller.origin, Some(len), clock::now());
            let latest = match project.is_empty() {
                true => Vec::new(),
                false => then.newest(PROJECT_MEMORIES, |origin| origin.project == *project)?,
            };
            let next = match compress {
                true => leases.take(&bank.name, Gaps::read(&now)?.ready(), Instant::now()),
                false => None,
            };
            let prompt = next.map(|block| view(&now, &bank, caller).compression(block));
            Ok(Ending {
                project: Some((project.clone(), latest)),
                prompt: prompt.transpose()?,
            })
        };
        view(&then, &bank, caller)
            .wake(part, ending)
            .map_err(refused)
    }

    /// Saves each text as one memory, all or none. The reply also carries what others wrote in
    /// the caller's project since its last request, and the next compression.
    pub fn note(&self, name: &BankName, note: &api::Note, caller: &Caller) -> Reply {
        let mut state = self.lock();
        let bank = state.bank(name, &caller.voice)?;
        let texts = entries(&note.texts, &bank.knobs)?;
        let now = clock::now();
        let at = note.at.map_or(now, |at| at.min(now));
        let told = state.told(&bank, &caller.origin)?;
        let State {
            store,
            leases,
            sessions,
        } = &mut *state;
        let (first, count, _) = store.note(
            &bank,
            clock::day(at),
            &texts,
            &note.request.to_string(),
            Stamp {
                at: Some(at),
                origin: &caller.origin,
            },
        )?;
        self.changed();
        let read = store.read(&bank);
        let news = match told {
            Some(told) => project_news(&read, &bank, told, caller)?,
            None => None,
        };
        sessions.told(&bank.name, &caller.origin, first.0 + count, now);
        let next = leases.take(&bank.name, Gaps::read(&read)?.ready(), Instant::now());
        Ok(view(&read, &bank, caller).noted(first, count, news, next)?)
    }

    /// What others wrote from memory `since` on, or since the caller last read the memory.
    pub fn news(&self, name: &BankName, since: Option<u64>, caller: &Caller) -> Reply {
        let mut state = self.lock();
        let (bank, origin) = (state.bank(name, &caller.voice)?, &caller.origin);
        let read = state.store.read(&bank);
        let len = read.memory_count()?;
        let (since, known) = match since.map(Some).unwrap_or(state.read(&bank, origin)?) {
            Some(since) => (since, true),
            None => (len.saturating_sub(UNKNOWN_READER as u64), false),
        };
        let others = read.since(since, |writer| !writer.is(origin))?;
        let (mut out, shown) = attributed(&others, &bank.knobs);
        let count = plural(others.len() as u64, "memory", "memories");
        if others.is_empty() {
            write!(out, "Nothing new from others since #{since}.").unwrap();
        } else if shown < others.len() {
            let older = caller.voice.say(Command::Recall);
            write!(
                out,
                "The newest {shown} of {count} from others since #{since}. Search the rest: {older}"
            )
            .unwrap();
        } else if known {
            write!(out, "{count} from others since #{since}.").unwrap();
        } else {
            write!(out, "The newest {count}.").unwrap();
        }
        state
            .sessions
            .saw(&bank.name, origin, Some(len), clock::now());
        Ok(out)
    }

    /// The next compression no other agent holds, or that none is free.
    pub fn next_nap(&self, name: &BankName, caller: &Caller) -> Reply {
        let mut state = self.lock();
        let bank = state.bank(name, &caller.voice)?;
        let State { store, leases, .. } = &mut *state;
        let read = store.read(&bank);
        let next = leases.take(&bank.name, Gaps::read(&read)?.ready(), Instant::now());
        Ok(view(&read, &bank, caller).nap(next)?)
    }

    pub fn nap(&self, name: &BankName, nap: &api::Nap, caller: &Caller) -> Reply {
        let mut state = self.lock();
        let bank = state.bank(name, &caller.voice)?;
        let State { store, leases, .. } = &mut *state;
        let block: Block = nap.block.parse().map_err(refuse)?;
        let text = bank.knobs.entry(&nap.text).map_err(refuse)?;
        store
            .save(&bank, block, &text, stamp(caller))
            .map_err(|error| refused(error, &caller.voice))?;
        self.changed();
        leases.release(&bank.name, block);
        let read = store.read(&bank);
        let next = leases.take(&bank.name, Gaps::read(&read)?.ready(), Instant::now());
        Ok(view(&read, &bank, caller).saved(block, next)?)
    }

    /// `range` opened into its pieces. One memory opens as the memories around it, after a line
    /// that says who wrote it and when.
    pub fn zoom(&self, name: &BankName, range: &str, caller: &Caller) -> Reply {
        let state = self.lock();
        let bank = state.bank(name, &caller.voice)?;
        let range: Range = range.trim().parse().map_err(refuse)?;
        let read = state.store.read(&bank);
        let pieces = view(&read, &bank, caller)
            .zoom(range)
            .map_err(|error| refused(error, &caller.voice))?;
        let written = match range.single() {
            Some(id) => read.written(id)?,
            None => None,
        };
        Ok(match written {
            Some((origin, Some(at))) => {
                let at = clock::minute(at);
                format!("#{range} was written by {origin} at {at}.\n{pieces}")
            }
            Some((origin, None)) => format!("#{range} was written by {origin}.\n{pieces}"),
            None => pieces,
        })
    }

    /// The newest memories that match `search`: all its terms, or failing that every word of
    /// them, or failing that most of the words.
    pub fn recall(&self, name: &BankName, search: &Search, caller: &Caller) -> Reply {
        let state = self.lock();
        let bank = state.bank(name, &caller.voice)?;
        let since = search.since.as_deref().map(edge).transpose()?;
        let until = search.until.as_deref().map(edge).transpose()?;
        let by = search.by.as_deref().map(str::to_lowercase);
        let project = search.project.as_deref().map(str::to_lowercase);
        let from = match since {
            Some(Edge::Id(id)) => id,
            _ => 0,
        };
        let holds = |name: &str, part: &str| name.to_lowercase().contains(part);
        let wants = |origin: &Origin| {
            let by = by
                .as_ref()
                .is_none_or(|by| holds(&origin.node, by) || holds(&origin.agent, by));
            by && project.as_ref().is_none_or(|p| holds(&origin.project, p))
        };
        let run = |recall: &mut Recall| {
            let mut line = String::new();
            state.store.read(&bank).scan(from, |memory| {
                let early =
                    matches!(since, Some(Edge::Day(day)) if *memory.date < *day.to_string());
                let late = match until {
                    Some(Edge::Id(id)) => memory.id > id,
                    Some(Edge::Day(day)) => *memory.date > *day.to_string(),
                    None => false,
                };
                if early || late || !wants(memory.origin) {
                    return;
                }
                line.clear();
                write!(line, "#{} {} {}", memory.id, memory.date, memory.text).unwrap();
                recall.offer(&line);
            })
        };
        let mut recall = Recall::new(Query::new(&search.terms), search.limit, &bank.knobs);
        run(&mut recall)?;
        if let Some(mut words) = recall.reword() {
            run(&mut words)?;
            recall = words;
        }
        Ok(recall.render(&caller.voice))
    }

    /// Drops the summary of `block` and every one built on it.
    pub fn forget(&self, name: &BankName, block: &str, caller: &Caller) -> Reply {
        let mut state = self.lock();
        let bank = state.bank(name, &caller.voice)?;
        let block: Block = block.trim().parse().map_err(refuse)?;
        let gone = state.store.forget(&bank, block, stamp(caller))?;
        self.changed();
        let nap = caller.voice.say(Command::NextNap);
        match gone {
            0 => Err(Failure::Refused(format!(
                "#{block} has no summary to forget. See what the memory holds: {}",
                caller.voice.say(Command::Wake)
            ))),
            1 => Ok(format!(
                "Forgot the summary of #{block}. Write it again: {nap}"
            )),
            gone => Ok(format!(
                "Forgot the summary of #{block} and {} built on it. Write them again: {nap}",
                plural(gone as u64 - 1, "summary", "summaries")
            )),
        }
    }

    /// Applies `settings`, all or none, and shows the knobs.
    pub fn config(&self, name: &BankName, settings: &[String], caller: &Caller) -> Reply {
        let mut state = self.lock();
        let bank = state.bank(name, &caller.voice)?;
        let mut knobs = bank.knobs;
        for setting in settings {
            knobs.apply(setting).map_err(refuse)?;
        }
        if !settings.is_empty() {
            state.store.set_knobs(&bank, &knobs)?;
        }
        Ok(knobs.show())
    }

    /// What the bank holds, who the caller is to it, and who else is at work.
    pub fn status(&self, name: &BankName, caller: &Caller) -> Reply {
        let mut state = self.lock();
        let bank = state.bank(name, &caller.voice)?;
        let read = state.store.read(&bank);
        let (tally, waiting) = (read.tally()?, Gaps::read(&read)?.count());
        let now = clock::now();
        let mut out = format!(
            "mnemosyned {}. {name} holds {} and {}.",
            env!("CARGO_PKG_VERSION"),
            plural(tally.memories, "memory", "memories"),
            plural(tally.summaries, "summary", "summaries"),
        );
        if waiting > 0 {
            let wait = plural(waiting, "compression waits", "compressions wait");
            write!(out, " {wait}: {}", caller.voice.say(Command::NextNap)).unwrap();
        }
        write!(out, "\nYou are {}.", caller.origin).unwrap();
        state.sessions.saw(&bank.name, &caller.origin, None, now);
        let since = now - ACTIVE.as_millis() as i64;
        let mut others = state.sessions.active(&bank.name, since);
        others.retain(|seen| !seen.origin.is(&caller.origin));
        if !others.is_empty() {
            out.push_str("\nAlso at work:");
            for seen in others {
                write!(out, "\n  {}, {}", seen.origin, clock::ago(seen.at, now)).unwrap();
            }
        }
        Ok(out)
    }

    /// Loads a whole bank into an empty one, keeping every id. Rows whose origin names no node
    /// come from the caller's.
    pub fn import(&self, name: &BankName, mut rows: Rows, caller: &Caller) -> Reply {
        let mut state = self.lock();
        let bank = state.bank(name, &caller.voice)?;
        if state.store.read(&bank).mark()? != 0 {
            return Err(Failure::Refused(format!(
                "The memory {name} is not empty; import goes only into a new memory. Create \
                 one under another name and import there."
            )));
        }
        let mut knobs = Knobs::default();
        for knob in Knob::ALL {
            knobs
                .set(knob, &rows.knobs.get(knob).to_string())
                .map_err(refuse)?;
        }
        for OriginRow(_, node, ..) in &mut rows.origins {
            if node.is_empty() {
                node.clone_from(&caller.origin.node);
            }
        }
        state
            .store
            .import(&bank, &rows, &knobs)
            .map_err(|error| match error {
                core::Error::Refused(refusal) => Failure::Refused(format!(
                    "Nothing was imported: a summary does not fit the tree its memories form. {}",
                    refusal.render(&caller.voice)
                )),
                core::Error::Store(error @ rusqlite::Error::FromSqlConversionFailure(..)) => {
                    Failure::Refused(format!("Nothing was imported: {error}."))
                }
                core::Error::Store(error) => Failure::Store(error),
            })?;
        self.changed();
        Ok(format!(
            "Imported {} and {} into {name}. Read it: {}",
            plural(rows.memories.len() as u64, "memory", "memories"),
            plural(rows.summaries.len() as u64, "summary", "summaries"),
            caller.voice.say(Command::Wake)
        ))
    }

    /// Everything written to the bank after a mark.
    pub fn rows(&self, name: &BankName, after: u64, voice: &Voice) -> Result<Rows, Failure> {
        let state = self.lock();
        let bank = state.bank(name, voice)?;
        Ok(state.store.read(&bank).rows(&bank, after)?)
    }

    /// Every bank at a glance.
    pub fn banks(&self) -> Result<Vec<BankRow>, Failure> {
        let state = self.lock();
        let banks = state.store.banks()?.into_iter().map(|bank| {
            let read = state.store.read(&bank);
            let tally = read.tally()?;
            Ok(BankRow {
                waiting: Gaps::read(&read)?.count(),
                name: bank.name,
                memories: tally.memories,
                summaries: tally.summaries,
                last: tally.last,
            })
        });
        banks.collect()
    }
}

impl State {
    fn bank(&self, name: &BankName, voice: &Voice) -> Result<Bank, Failure> {
        self.store.bank(name.as_str())?.ok_or_else(|| {
            Failure::Missing(format!(
                "No memory is named {name}. If that is the name you meant, create it: {}",
                voice.say(Command::Init)
            ))
        })
    }

    /// The first memory `origin`'s session has not read, if anything says how far it got.
    fn read(&self, bank: &Bank, origin: &Origin) -> rusqlite::Result<Option<u64>> {
        match self.sessions.read(&bank.name, origin) {
            Some(next) => Ok(Some(next)),
            None => self.after_last_written(bank, origin),
        }
    }

    /// The first memory no reply told `origin`'s session about.
    fn told(&self, bank: &Bank, origin: &Origin) -> rusqlite::Result<Option<u64>> {
        match self.sessions.next(&bank.name, origin) {
            Some(next) => Ok(Some(next)),
            None => self.after_last_written(bank, origin),
        }
    }

    fn after_last_written(&self, bank: &Bank, origin: &Origin) -> rusqlite::Result<Option<u64>> {
        let last = self
            .store
            .read(bank)
            .newest(1, |writer| writer.is(origin))?;
        Ok(last.last().map(|memory| memory.id.0 + 1))
    }
}

/// What others wrote in the caller's project from memory `from` on, if they did.
fn project_news(
    read: &Reader,
    bank: &Bank,
    from: u64,
    caller: &Caller,
) -> rusqlite::Result<Option<String>> {
    let origin = &caller.origin;
    if origin.project.is_empty() {
        return Ok(None);
    }
    let others = read.since(from, |writer| {
        writer.project == origin.project && !writer.is(origin)
    })?;
    if others.is_empty() {
        return Ok(None);
    }
    let shown = &others[others.len().saturating_sub(TOLD)..];
    let (lines, _) = attributed(shown, &bank.knobs);
    let mut out = format!("Meanwhile others wrote in {}:\n{lines}", origin.project);
    if shown.len() < others.len() {
        let all = caller.voice.say(Command::News(Some(from)));
        write!(
            out,
            "The newest {} of {}. Read them all: {all}",
            shown.len(),
            others.len()
        )
        .unwrap();
    } else {
        out.pop();
    }
    Ok(Some(out))
}

fn view<'a>(reader: &'a Reader<'a>, bank: &'a Bank, caller: &'a Caller) -> View<'a, Reader<'a>> {
    View {
        snapshot: reader,
        knobs: &bank.knobs,
        voice: &caller.voice,
    }
}

fn entries(texts: &[String], knobs: &Knobs) -> Result<Vec<Entry>, Failure> {
    if texts.is_empty() {
        return Err(refuse(core::EntryError::Empty));
    }
    let entries = (1..).zip(texts).map(|(n, text)| {
        knobs.entry(text).map_err(|error| match texts.len() {
            1 => refuse(error),
            all => Failure::Refused(format!("Nothing was saved. Line {n} of {all}: {error}")),
        })
    });
    entries.collect()
}

/// Where a search starts or ends.
#[derive(Clone, Copy)]
enum Edge {
    Id(u64),
    Day(Date),
}

fn edge(text: &str) -> Result<Edge, Failure> {
    let text = text.trim();
    if let Ok(id) = text.strip_prefix('#').unwrap_or(text).parse() {
        return Ok(Edge::Id(id));
    }
    text.parse().map(Edge::Day).map_err(|_| {
        Failure::Refused(format!(
            "\"{text}\" is neither a memory nor a day. Write one like 2341 or 2026-12-01."
        ))
    })
}

fn stamp(caller: &Caller) -> Stamp<'_> {
    Stamp {
        at: Some(clock::now()),
        origin: &caller.origin,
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
