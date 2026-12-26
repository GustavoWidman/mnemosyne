//! Every bank in one SQLite database. The server is its only writer, and every write is one
//! transaction.
//!
//! A bank is one memory: its knobs, its log of memories and its summaries. `seq` numbers what
//! changes in a bank, in order, and the bank's own `seq` is its mark. A read at a mark sees
//! exactly the rows whose `seq` is at most that mark, and a replica that has every row up to a
//! mark catches up with the rows past it. A forgotten summary keeps its row, with no text and a
//! `seq` of its own, so replicas hear of it like of anything else.

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

use crate::api::{MemoryRow, OriginRow, Rows, SummaryRow};
use crate::core::{
    Block, Date, Entry, Error, Knobs, Level, Memory, MemoryId, Origin, Refusal, Snapshot, admit,
};

const SCHEMA_VERSION: i64 = 2;

const SCHEMA: &str = "
CREATE TABLE banks (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL UNIQUE,
    created INTEGER NOT NULL,
    wake_lines INTEGER NOT NULL,
    entry_bytes INTEGER NOT NULL,
    part_bytes INTEGER NOT NULL,
    part_lines INTEGER NOT NULL,
    seq INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE origins (
    id INTEGER PRIMARY KEY,
    node TEXT NOT NULL,
    agent TEXT NOT NULL,
    project TEXT NOT NULL,
    session TEXT NOT NULL,
    UNIQUE (node, agent, project, session)
) STRICT;

CREATE TABLE memories (
    bank INTEGER NOT NULL REFERENCES banks (id),
    id INTEGER NOT NULL,
    seq INTEGER NOT NULL,
    date TEXT NOT NULL,
    at INTEGER,
    origin INTEGER NOT NULL REFERENCES origins (id),
    text TEXT NOT NULL,
    PRIMARY KEY (bank, id)
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX memories_by_seq ON memories (bank, seq);
CREATE INDEX memories_by_origin ON memories (bank, origin, id);

CREATE TABLE summaries (
    bank INTEGER NOT NULL REFERENCES banks (id),
    size INTEGER NOT NULL,
    idx INTEGER NOT NULL,
    seq INTEGER NOT NULL,
    at INTEGER,
    origin INTEGER NOT NULL REFERENCES origins (id),
    text TEXT,
    PRIMARY KEY (bank, size, idx)
) STRICT, WITHOUT ROWID;
CREATE UNIQUE INDEX summaries_by_seq ON summaries (bank, seq);
CREATE INDEX summaries_missing ON summaries (bank, size, idx) WHERE text IS NULL;

CREATE TABLE requests (
    bank INTEGER NOT NULL REFERENCES banks (id),
    request TEXT NOT NULL,
    first INTEGER NOT NULL,
    count INTEGER NOT NULL,
    PRIMARY KEY (bank, request)
) STRICT, WITHOUT ROWID;
";

/// Who writes a row, and when by the server's clock, in unix milliseconds. Rows from a memory
/// that kept no times have none.
#[derive(Clone, Copy, Debug)]
pub struct Stamp<'a> {
    pub at: Option<i64>,
    pub origin: &'a Origin,
}

/// One bank: the key of its rows, and its knobs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bank {
    id: i64,
    pub name: String,
    pub knobs: Knobs,
}

/// A bank at a glance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tally {
    pub memories: u64,
    pub summaries: u64,
    /// When anything was last written, if that is known.
    pub last: Option<i64>,
}

pub struct Store {
    db: Connection,
    origins: Origins,
}

/// Every origin, as the database numbers them.
#[derive(Debug, Default)]
struct Origins {
    ids: HashMap<Origin, i64>,
    by_id: HashMap<i64, Origin>,
}

impl Origins {
    fn insert(&mut self, id: i64, origin: Origin) {
        self.ids.insert(origin.clone(), id);
        self.by_id.insert(id, origin);
    }
}

/// Opens the database at `path`. One that is missing is created for this user's eyes alone, and
/// so are the files SQLite puts next to it.
pub(crate) fn own(path: &Path) -> rusqlite::Result<Connection> {
    use std::os::unix::fs::OpenOptionsExt;
    let mut create = std::fs::OpenOptions::new();
    create.append(true).create_new(true).mode(0o600);
    // SQLite says what is wrong with a path that cannot be made
    let _ = create.open(path);
    Connection::open(path)
}

impl Store {
    /// Opens the database at `path`, creating it and its tables when missing.
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let mut db = own(path)?;
        db.set_prepared_statement_cache_capacity(64);
        db.pragma_update(None, "journal_mode", "wal")?;
        db.pragma_update(None, "synchronous", "full")?;
        db.pragma_update(None, "foreign_keys", "on")?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
        match version {
            0 => {
                tx.execute_batch(SCHEMA)?;
                tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
            }
            SCHEMA_VERSION => {}
            other => {
                let why = format!(
                    "the database has layout {other}, and this mnemosyned reads layout \
                     {SCHEMA_VERSION}; export it with the mnemosyned that wrote it"
                );
                let code = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN);
                return Err(rusqlite::Error::SqliteFailure(code, Some(why)));
            }
        }
        tx.commit()?;
        let mut origins = Origins::default();
        db.prepare("SELECT id, node, agent, project, session FROM origins")?
            .query_map([], |row| {
                let origin = Origin {
                    node: row.get(1)?,
                    agent: row.get(2)?,
                    project: row.get(3)?,
                    session: row.get(4)?,
                };
                origins.insert(row.get(0)?, origin);
                Ok(())
            })?
            .collect::<rusqlite::Result<()>>()?;
        Ok(Self { db, origins })
    }

    /// Creates the bank with default knobs. Returns false when it already existed.
    pub fn create(&mut self, name: &str, at: i64) -> rusqlite::Result<bool> {
        let knobs = Knobs::default();
        let added = self.db.execute(
            "INSERT INTO banks (name, created, wake_lines, entry_bytes, part_bytes, part_lines)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (name) DO NOTHING",
            params![
                name,
                at,
                knobs.wake_lines as i64,
                knobs.entry_bytes as i64,
                knobs.part_bytes as i64,
                knobs.part_lines as i64
            ],
        )?;
        Ok(added == 1)
    }

    /// The bank named `name`, if there is one.
    pub fn bank(&self, name: &str) -> rusqlite::Result<Option<Bank>> {
        self.db
            .prepare_cached(
                "SELECT id, name, wake_lines, entry_bytes, part_bytes, part_lines
                 FROM banks WHERE name = ?1",
            )?
            .query_row([name], bank)
            .optional()
    }

    /// Every bank, by name.
    pub fn banks(&self) -> rusqlite::Result<Vec<Bank>> {
        self.db
            .prepare_cached(
                "SELECT id, name, wake_lines, entry_bytes, part_bytes, part_lines
                 FROM banks ORDER BY name",
            )?
            .query_map([], bank)?
            .collect()
    }

    pub fn set_knobs(&mut self, bank: &Bank, knobs: &Knobs) -> rusqlite::Result<()> {
        set_knobs(&self.db, bank, knobs)
    }

    /// Reads the bank as it is now.
    pub fn read(&self, bank: &Bank) -> Reader<'_> {
        Reader {
            db: &self.db,
            origins: &self.origins,
            bank: bank.id,
            mark: None,
        }
    }

    /// Reads the bank at `mark`: the memories and summaries written up to it. Every part of one
    /// wake document reads the same rows, however many are written meanwhile. A mark the bank
    /// has not reached is refused.
    pub fn read_at(&self, bank: &Bank, mark: u64) -> Result<Reader<'_>, Error<rusqlite::Error>> {
        let read = self.read(bank);
        let now = read.mark().map_err(Error::Store)?;
        if mark > now {
            return Err(Refusal::Future { mark, now }.into());
        }
        Ok(Reader {
            mark: Some(mark as i64),
            ..read
        })
    }

    /// Appends `texts` as one memory each, all or none, or finds the ones `request` already
    /// wrote. Returns the first one's id and how many there are, and whether this call wrote
    /// them.
    pub fn note(
        &mut self,
        bank: &Bank,
        date: Date,
        texts: &[Entry],
        request: &str,
        stamp: Stamp,
    ) -> rusqlite::Result<(MemoryId, u64, bool)> {
        let origin = self.origin(stamp.origin)?;
        let tx = self.write()?;
        let written = tx
            .prepare_cached("SELECT first, count FROM requests WHERE bank = ?1 AND request = ?2")?
            .query_row(params![bank.id, request], |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, i64>(1)?))
            })
            .optional()?;
        if let Some((first, count)) = written {
            return Ok((MemoryId(first as u64), count as u64, false));
        }
        let first = len(&tx, bank.id)?;
        for (id, text) in (first..).zip(texts) {
            append(&tx, bank.id, id, &date.to_string(), text, origin, stamp.at)?;
        }
        tx.prepare_cached(
            "INSERT INTO requests (bank, request, first, count) VALUES (?1, ?2, ?3, ?4)",
        )?
        .execute(params![bank.id, request, first, texts.len() as i64])?;
        tx.commit()?;
        Ok((MemoryId(first as u64), texts.len() as u64, true))
    }

    /// Saves the summary of `block` if [`admit`] accepts it.
    pub fn save(
        &mut self,
        bank: &Bank,
        block: Block,
        text: &Entry,
        stamp: Stamp,
    ) -> Result<(), Error<rusqlite::Error>> {
        admit(&self.read(bank), block)?;
        let origin = self.origin(stamp.origin).map_err(Error::Store)?;
        let tx = self.write().map_err(Error::Store)?;
        summarize(&tx, bank.id, block, Some(text), origin, stamp.at).map_err(Error::Store)?;
        tx.commit().map_err(Error::Store)
    }

    /// Drops the summary of `block` and those built on it, which are of every block that covers
    /// it. The memories stay. Returns how many summaries went.
    pub fn forget(&mut self, bank: &Bank, block: Block, stamp: Stamp) -> rusqlite::Result<usize> {
        let origin = self.origin(stamp.origin)?;
        let read = self.read(bank);
        let len = read.memory_count()?;
        let mut gone = Vec::new();
        let mut size = block.size();
        while size <= len {
            let covers = Block::new(block.lo() / size * size, size).expect("an aligned block");
            if read.summary(covers)?.is_some() {
                gone.push(covers);
            }
            size *= 2;
        }
        if gone.first() != Some(&block) {
            return Ok(0);
        }
        let tx = self.write()?;
        for block in &gone {
            summarize(&tx, bank.id, *block, None, origin, stamp.at)?;
        }
        tx.commit()?;
        Ok(gone.len())
    }

    /// Loads `rows` into the bank, which must be empty, keeping every memory's id. The
    /// summaries go in smallest first, each once [`admit`] accepts it; one it turns down rolls
    /// the whole import back.
    pub fn import(
        &mut self,
        bank: &Bank,
        rows: &Rows,
        knobs: &Knobs,
    ) -> Result<(), Error<rusqlite::Error>> {
        let mut origins = HashMap::new();
        for OriginRow(id, node, agent, project, session) in &rows.origins {
            let origin = Origin {
                node: node.clone(),
                agent: agent.clone(),
                project: project.clone(),
                session: session.clone(),
            };
            let own = self.origin(&origin).map_err(Error::Store)?;
            origins.insert(*id, own);
        }
        let origin = |id: &i64| -> Result<i64, Error<rusqlite::Error>> {
            let known = origins.get(id).copied();
            known.ok_or_else(|| Error::Store(corrupt(format!("no origin {id}"))))
        };
        let entry = |text: &str| stored(text).map_err(Error::Store);
        let tx = self
            .db
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(Error::Store)?;
        set_knobs(&tx, bank, knobs).map_err(Error::Store)?;
        for (at, MemoryRow(id, date, written, by, text)) in (0..).zip(&rows.memories) {
            if *id != at {
                let why = format!("memory #{id} is out of place at #{at}");
                return Err(Error::Store(corrupt(why)));
            }
            let (id, by) = (at as i64, origin(by)?);
            append(&tx, bank.id, id, date, &entry(text)?, by, *written).map_err(Error::Store)?;
        }
        let mut summaries: Vec<&SummaryRow> = rows.summaries.iter().collect();
        summaries.sort_by_key(|SummaryRow(lo, size, ..)| (*size, *lo));
        for SummaryRow(lo, size, written, by, text) in summaries {
            let Some(text) = text else { continue };
            let block = Block::new(*lo, *size)
                .map_err(|error| Error::Store(corrupt(format!("summary {lo}+{size}: {error}"))))?;
            let read = Reader {
                db: &tx,
                origins: &self.origins,
                bank: bank.id,
                mark: None,
            };
            admit(&read, block)?;
            let (text, by) = (entry(text)?, origin(by)?);
            summarize(&tx, bank.id, block, Some(&text), by, *written).map_err(Error::Store)?;
        }
        tx.commit().map_err(Error::Store)
    }

    /// The database's number for `origin`, which it gets on its first write.
    fn origin(&mut self, origin: &Origin) -> rusqlite::Result<i64> {
        if let Some(id) = self.origins.ids.get(origin) {
            return Ok(*id);
        }
        let id = self.db.query_row(
            "INSERT INTO origins (node, agent, project, session) VALUES (?1, ?2, ?3, ?4)
             RETURNING id",
            [
                &origin.node,
                &origin.agent,
                &origin.project,
                &origin.session,
            ],
            |row| row.get(0),
        )?;
        self.origins.insert(id, origin.clone());
        Ok(id)
    }

    fn write(&mut self) -> rusqlite::Result<Transaction<'_>> {
        self.db
            .transaction_with_behavior(TransactionBehavior::Immediate)
    }
}

fn bank(row: &rusqlite::Row) -> rusqlite::Result<Bank> {
    let knob = |at| row.get::<_, i64>(at).map(|value| value as usize);
    Ok(Bank {
        id: row.get(0)?,
        name: row.get(1)?,
        knobs: Knobs {
            wake_lines: knob(2)?,
            entry_bytes: knob(3)?,
            part_bytes: knob(4)?,
            part_lines: knob(5)?,
        },
    })
}

fn set_knobs(db: &Connection, bank: &Bank, knobs: &Knobs) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE banks SET wake_lines = ?2, entry_bytes = ?3, part_bytes = ?4, part_lines = ?5
         WHERE id = ?1",
        params![
            bank.id,
            knobs.wake_lines as i64,
            knobs.entry_bytes as i64,
            knobs.part_bytes as i64,
            knobs.part_lines as i64
        ],
    )?;
    Ok(())
}

/// How many memories the bank holds, which is the next one's id.
fn len(db: &Connection, bank: i64) -> rusqlite::Result<i64> {
    db.prepare_cached("SELECT coalesce(max(id) + 1, 0) FROM memories WHERE bank = ?1")?
        .query_row([bank], |row| row.get(0))
}

fn next_seq(tx: &Transaction, bank: i64) -> rusqlite::Result<i64> {
    tx.prepare_cached("UPDATE banks SET seq = seq + 1 WHERE id = ?1 RETURNING seq")?
        .query_row([bank], |row| row.get(0))
}

fn append(
    tx: &Transaction,
    bank: i64,
    id: i64,
    date: &str,
    text: &Entry,
    origin: i64,
    at: Option<i64>,
) -> rusqlite::Result<()> {
    let seq = next_seq(tx, bank)?;
    tx.prepare_cached(
        "INSERT INTO memories (bank, id, seq, date, at, origin, text)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
    )?
    .execute(params![bank, id, seq, date, at, origin, text.as_str()])?;
    Ok(())
}

/// Writes the summary of `block`, or that it has none any more. Blocks before it at its size
/// that never had one get a row that says so, which keeps every size's rows gapless.
fn summarize(
    tx: &Transaction,
    bank: i64,
    block: Block,
    text: Option<&Entry>,
    origin: i64,
    at: Option<i64>,
) -> rusqlite::Result<()> {
    let (size, index) = (block.size() as i64, block.index() as i64);
    for passed in written(tx, bank, size, i64::MAX)?..index {
        put(tx, bank, (size, passed), None, origin, at)?;
    }
    put(tx, bank, (size, index), text, origin, at)
}

fn put(
    tx: &Transaction,
    bank: i64,
    (size, index): (i64, i64),
    text: Option<&Entry>,
    origin: i64,
    at: Option<i64>,
) -> rusqlite::Result<()> {
    let seq = next_seq(tx, bank)?;
    tx.prepare_cached(
        "INSERT INTO summaries (bank, size, idx, seq, at, origin, text)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (bank, size, idx) DO UPDATE
         SET seq = excluded.seq, at = excluded.at, origin = excluded.origin, text = excluded.text",
    )?
    .execute(params![
        bank,
        size,
        index,
        seq,
        at,
        origin,
        text.map(Entry::as_str)
    ])?;
    Ok(())
}

/// How many rows the summaries of `size` have up to `mark`.
fn written(db: &Connection, bank: i64, size: i64, mark: i64) -> rusqlite::Result<i64> {
    let last = db
        .prepare_cached(
            "SELECT idx + 1 FROM summaries
             WHERE bank = ?1 AND size = ?2 AND seq <= ?3 ORDER BY idx DESC LIMIT 1",
        )?
        .query_row(params![bank, size, mark], |row| row.get(0))
        .optional()?;
    Ok(last.unwrap_or(0))
}

/// A read of one bank. With a `mark`, it sees only the memories and summaries whose `seq` is at
/// most the mark; without one, everything.
pub struct Reader<'a> {
    db: &'a Connection,
    origins: &'a Origins,
    bank: i64,
    mark: Option<i64>,
}

/// One memory as [`Reader::scan`] passes it by.
pub struct Scanned<'a> {
    pub id: u64,
    pub date: &'a str,
    pub text: &'a str,
    pub origin: &'a Origin,
}

impl Reader<'_> {
    /// Hands every memory from id `from` on to `each`, oldest first, without holding the log.
    pub fn scan(&self, from: u64, mut each: impl FnMut(Scanned)) -> rusqlite::Result<()> {
        let mut statement = self.db.prepare_cached(
            "SELECT id, date, text, origin FROM memories
             WHERE bank = ?1 AND id >= ?2 ORDER BY id",
        )?;
        let from = i64::try_from(from).unwrap_or(i64::MAX);
        let mut rows = statement.query(params![self.bank, from])?;
        while let Some(row) = rows.next()? {
            each(Scanned {
                id: row.get::<_, i64>(0)? as u64,
                date: row.get_ref(1)?.as_str()?,
                text: row.get_ref(2)?.as_str()?,
                origin: self.known(row.get(3)?)?,
            });
        }
        Ok(())
    }

    /// The memories from id `from` on that `keep` wants, by who wrote them, and who that was.
    pub fn since(
        &self,
        from: u64,
        keep: impl Fn(&Origin) -> bool,
    ) -> rusqlite::Result<Vec<(Origin, Memory)>> {
        let mut statement = self.db.prepare_cached(
            "SELECT id, date, text, origin FROM memories
             WHERE bank = ?1 AND id >= ?2 ORDER BY id",
        )?;
        let from = i64::try_from(from).unwrap_or(i64::MAX);
        let mut rows = statement.query(params![self.bank, from])?;
        let mut found = Vec::new();
        while let Some(row) = rows.next()? {
            let origin = self.known(row.get(3)?)?;
            if keep(origin) {
                found.push((origin.clone(), memory(row)?));
            }
        }
        Ok(found)
    }

    /// The newest `limit` memories whose origin `keep` wants, oldest first.
    pub fn newest(
        &self,
        limit: usize,
        keep: impl Fn(&Origin) -> bool,
    ) -> rusqlite::Result<Vec<Memory>> {
        let mut statement = self.db.prepare_cached(
            "SELECT id, date, text FROM memories
             WHERE bank = ?1 AND origin = ?2 AND seq <= ?3 ORDER BY id DESC LIMIT ?4",
        )?;
        let mut found = Vec::new();
        for (id, origin) in &self.origins.by_id {
            if keep(origin) {
                let of = params![self.bank, id, self.limit(), limit as i64];
                for row in statement.query_map(of, memory)? {
                    found.push(row?);
                }
            }
        }
        found.sort_by_key(|memory: &Memory| memory.id);
        found.drain(..found.len().saturating_sub(limit));
        Ok(found)
    }

    /// Who wrote a memory and when, if there is such a memory.
    pub fn written(&self, id: MemoryId) -> rusqlite::Result<Option<(Origin, Option<i64>)>> {
        let row = self
            .db
            .prepare_cached("SELECT origin, at FROM memories WHERE bank = ?1 AND id = ?2")?
            .query_row(params![self.bank, id.0 as i64], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        row.map(|(origin, at)| Ok((self.known(origin)?.clone(), at)))
            .transpose()
    }

    pub fn tally(&self) -> rusqlite::Result<Tally> {
        let summaries: i64 = self
            .db
            .prepare_cached("SELECT count(*) FROM summaries WHERE bank = ?1 AND text IS NOT NULL")?
            .query_row([self.bank], |row| row.get(0))?;
        let last = self
            .db
            .prepare_cached(
                "SELECT max(at) FROM (
                     SELECT at FROM (SELECT at FROM memories WHERE bank = ?1
                                     ORDER BY seq DESC LIMIT 1)
                     UNION ALL
                     SELECT at FROM (SELECT at FROM summaries WHERE bank = ?1
                                     ORDER BY seq DESC LIMIT 1))",
            )?
            .query_row([self.bank], |row| row.get(0))?;
        Ok(Tally {
            memories: self.memory_count()?,
            summaries: summaries as u64,
            last,
        })
    }

    /// Everything written after the mark `after`, in a bank as [`Bank`] describes it. After 0
    /// that is the whole bank, forgotten summaries left out.
    pub fn rows(&self, bank: &Bank, after: u64) -> rusqlite::Result<Rows> {
        let since = params![self.bank, i64::try_from(after).unwrap_or(i64::MAX)];
        let memories: Vec<MemoryRow> = self
            .db
            .prepare_cached(
                "SELECT id, date, at, origin, text FROM memories
                 WHERE bank = ?1 AND seq > ?2 ORDER BY id",
            )?
            .query_map(since, |row| {
                Ok(MemoryRow(
                    row.get::<_, i64>(0)? as u64,
                    row.get(1)?,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let summaries: Vec<SummaryRow> = self
            .db
            .prepare_cached(
                "SELECT idx * size, size, at, origin, text FROM summaries
                 WHERE bank = ?1 AND seq > ?2 AND (?2 > 0 OR text IS NOT NULL)
                 ORDER BY size, idx",
            )?
            .query_map(since, |row| {
                Ok(SummaryRow(
                    row.get::<_, i64>(0)? as u64,
                    row.get::<_, i64>(1)? as u64,
                    row.get(2)?,
                    row.get(3)?,
                    row.get(4)?,
                ))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut writers: Vec<i64> = memories
            .iter()
            .map(|MemoryRow(_, _, _, origin, _)| *origin)
            .chain(
                summaries
                    .iter()
                    .map(|SummaryRow(_, _, _, origin, _)| *origin),
            )
            .collect();
        writers.sort_unstable();
        writers.dedup();
        let origins = writers
            .into_iter()
            .map(|id| {
                let origin = self.known(id)?.clone();
                Ok(OriginRow(
                    id,
                    origin.node,
                    origin.agent,
                    origin.project,
                    origin.session,
                ))
            })
            .collect::<rusqlite::Result<_>>()?;
        let epoch = self
            .db
            .prepare_cached("SELECT created FROM banks WHERE id = ?1")?
            .query_row([self.bank], |row| row.get(0))?;
        Ok(Rows {
            bank: bank.name.clone(),
            epoch,
            mark: self.mark()?,
            knobs: bank.knobs,
            origins,
            memories,
            summaries,
        })
    }

    fn known(&self, origin: i64) -> rusqlite::Result<&Origin> {
        let known = self.origins.by_id.get(&origin);
        known.ok_or_else(|| corrupt(format!("no origin {origin}")))
    }

    fn limit(&self) -> i64 {
        self.mark.unwrap_or(i64::MAX)
    }
}

impl Snapshot for Reader<'_> {
    type Error = rusqlite::Error;

    fn mark(&self) -> rusqlite::Result<u64> {
        match self.mark {
            Some(mark) => Ok(mark as u64),
            None => self
                .db
                .prepare_cached("SELECT seq FROM banks WHERE id = ?1")?
                .query_row([self.bank], |row| Ok(row.get::<_, i64>(0)? as u64)),
        }
    }

    /// The memories within a mark are always the first ones, so the last one gives the count.
    fn memory_count(&self) -> rusqlite::Result<u64> {
        let last = self
            .db
            .prepare_cached(
                "SELECT id + 1 FROM memories WHERE bank = ?1 AND seq <= ?2
                 ORDER BY seq DESC LIMIT 1",
            )?
            .query_row(params![self.bank, self.limit()], |row| row.get::<_, i64>(0))
            .optional()?;
        Ok(last.unwrap_or(0) as u64)
    }

    fn memory(&self, id: MemoryId) -> rusqlite::Result<Memory> {
        self.db
            .prepare_cached("SELECT id, date, text FROM memories WHERE bank = ?1 AND id = ?2")?
            .query_row(params![self.bank, id.0 as i64], memory)
    }

    fn summary(&self, block: Block) -> rusqlite::Result<Option<Entry>> {
        let (size, index) = (block.size() as i64, block.index() as i64);
        let text = self
            .db
            .prepare_cached(
                "SELECT text FROM summaries
                 WHERE bank = ?1 AND size = ?2 AND idx = ?3 AND seq <= ?4",
            )?
            .query_row(params![self.bank, size, index, self.limit()], |row| {
                row.get_ref(0)?.as_str_or_null()?.map(stored).transpose()
            })
            .optional()?;
        Ok(text.flatten())
    }

    fn level(&self, size: u64) -> rusqlite::Result<Level> {
        let written = written(self.db, self.bank, size as i64, self.limit())?;
        let missing = self
            .db
            .prepare_cached(
                "SELECT idx FROM summaries
                 WHERE bank = ?1 AND size = ?2 AND text IS NULL AND idx < ?3 ORDER BY idx",
            )?
            .query_map(params![self.bank, size as i64, written], |row| {
                Ok(row.get::<_, i64>(0)? as u64)
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Level {
            written: written as u64,
            missing,
        })
    }
}

/// A memory from a row that starts with its id, date and text.
fn memory(row: &rusqlite::Row) -> rusqlite::Result<Memory> {
    let id = MemoryId(row.get::<_, i64>(0)? as u64);
    let date = row.get_ref(1)?.as_str()?.parse();
    Ok(Memory {
        id,
        date: date.map_err(|error| corrupt(format!("memory #{id}: {error}")))?,
        text: stored(row.get_ref(2)?.as_str()?)?,
    })
}

fn stored(text: &str) -> rusqlite::Result<Entry> {
    Entry::stored(text).map_err(|error| corrupt(error.to_string()))
}

fn corrupt(what: String) -> rusqlite::Error {
    let why = format!("corrupt row: {what}");
    rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, why.into())
}
