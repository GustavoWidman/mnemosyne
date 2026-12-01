//! Every bank in one SQLite database. The server is its only writer, and every write is one
//! transaction.
//!
//! A bank is one memory: its knobs, its log of memories and its summaries. `seq` numbers the
//! bank's memories and summaries together in the order they were written, and the bank's own
//! `seq` is its mark: a read at a mark sees exactly the rows whose `seq` is at most that mark.

use std::path::Path;

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};

use crate::core::{
    Block, Date, Entry, Error, Knobs, Memory, MemoryId, Refusal, Snapshot, Span, admit,
};

const SCHEMA_VERSION: i64 = 1;

const SCHEMA: &str = "
CREATE TABLE banks (
    name TEXT PRIMARY KEY,
    wake_lines INTEGER NOT NULL,
    entry_bytes INTEGER NOT NULL,
    part_bytes INTEGER NOT NULL,
    part_lines INTEGER NOT NULL,
    seq INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE memories (
    bank TEXT NOT NULL REFERENCES banks (name),
    id INTEGER NOT NULL,
    date TEXT NOT NULL,
    text TEXT NOT NULL,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    source TEXT NOT NULL,
    request TEXT,
    PRIMARY KEY (bank, id),
    UNIQUE (bank, request)
) STRICT;

CREATE TABLE summaries (
    bank TEXT NOT NULL REFERENCES banks (name),
    size INTEGER NOT NULL,
    idx INTEGER NOT NULL,
    text TEXT NOT NULL,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    source TEXT NOT NULL,
    PRIMARY KEY (bank, size, idx)
) STRICT;
";

/// Who wrote a row and when: the server's clock in unix milliseconds, and who the server let in
/// to write it.
#[derive(Clone, Copy, Debug)]
pub struct Stamp<'a> {
    pub at: i64,
    pub source: &'a str,
}

/// Who wrote a row and when, as the store keeps it: the [`Stamp`] it was written with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// The server's clock, in unix milliseconds.
    pub at: i64,
    pub source: String,
}

/// The summaries `forget` drops for a block: the block's own, and every summary at its size and
/// above that covers it or comes after it. `?1` is the bank, `?2` the block's size, `?3` its
/// first memory.
const FORGOTTEN: &str = "bank = ?1 AND size >= ?2 AND (idx + 1) * size > ?3";

/// The content of one bank, oldest first: what import takes and export gives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Contents {
    pub knobs: Knobs,
    pub memories: Vec<(Date, Entry)>,
    /// Ordered by size, then by position.
    pub summaries: Vec<(Block, Entry)>,
}

pub struct Store {
    db: Connection,
}

impl Store {
    /// Opens the database at `path`, creating it and its tables when missing.
    pub fn open(path: &Path) -> rusqlite::Result<Self> {
        let mut db = Connection::open(path)?;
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
            newer => {
                let why = format!(
                    "the database has layout {newer}, newer than this mnemosyned's \
                     {SCHEMA_VERSION}; run a newer mnemosyned"
                );
                let code = rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_CANTOPEN);
                return Err(rusqlite::Error::SqliteFailure(code, Some(why)));
            }
        }
        tx.commit()?;
        Ok(Self { db })
    }

    /// Creates the bank with default knobs. Returns false when it already existed.
    pub fn create(&mut self, bank: &str) -> rusqlite::Result<bool> {
        let knobs = Knobs::default();
        let added = self.db.execute(
            "INSERT INTO banks (name, wake_lines, entry_bytes, part_bytes, part_lines)
             VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (name) DO NOTHING",
            params![
                bank,
                knobs.wake_lines as i64,
                knobs.entry_bytes as i64,
                knobs.part_bytes as i64,
                knobs.part_lines as i64
            ],
        )?;
        Ok(added == 1)
    }

    /// The bank's knobs, or `None` when no bank has that name.
    pub fn knobs(&self, bank: &str) -> rusqlite::Result<Option<Knobs>> {
        self.db
            .query_row(
                "SELECT wake_lines, entry_bytes, part_bytes, part_lines FROM banks WHERE name = ?1",
                [bank],
                |row| {
                    Ok(Knobs {
                        wake_lines: row.get::<_, i64>(0)? as usize,
                        entry_bytes: row.get::<_, i64>(1)? as usize,
                        part_bytes: row.get::<_, i64>(2)? as usize,
                        part_lines: row.get::<_, i64>(3)? as usize,
                    })
                },
            )
            .optional()
    }

    pub fn set_knobs(&mut self, bank: &str, knobs: &Knobs) -> rusqlite::Result<()> {
        set_knobs(&self.db, bank, knobs)
    }

    /// Reads the bank as it is now.
    pub fn read<'a>(&'a self, bank: &'a str) -> Reader<'a> {
        Reader {
            db: &self.db,
            bank,
            mark: None,
        }
    }

    /// Reads the bank at `mark`: the memories and summaries written up to it. Every part of one
    /// wake document reads the same rows, however many are written meanwhile. A mark the bank
    /// has not reached is refused.
    pub fn read_at<'a>(
        &'a self,
        bank: &'a str,
        mark: u64,
    ) -> Result<Reader<'a>, Error<rusqlite::Error>> {
        let now = self.read(bank).mark().map_err(Error::Store)?;
        if mark > now {
            return Err(Refusal::Future { mark, now }.into());
        }
        Ok(Reader {
            db: &self.db,
            bank,
            mark: Some(mark as i64),
        })
    }

    /// Appends a memory, or finds the one `request` already wrote. The bool says whether this
    /// call wrote it.
    pub fn note(
        &mut self,
        bank: &str,
        date: Date,
        text: &Entry,
        request: &str,
        stamp: Stamp,
    ) -> rusqlite::Result<(MemoryId, bool)> {
        let tx = self.write()?;
        let existing: Option<i64> = tx
            .query_row(
                "SELECT id FROM memories WHERE bank = ?1 AND request = ?2",
                params![bank, request],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(id) = existing {
            return Ok((MemoryId(id as u64), false));
        }
        let id = append(&tx, bank, date, text, Some(request), stamp)?;
        tx.commit()?;
        Ok((id, true))
    }

    /// Saves the summary of `block` if [`admit`] accepts it.
    pub fn save(
        &mut self,
        bank: &str,
        block: Block,
        text: &Entry,
        stamp: Stamp,
    ) -> Result<(), Error<rusqlite::Error>> {
        let tx = self.write().map_err(Error::Store)?;
        summarize(&tx, bank, block, text, stamp)?;
        tx.commit().map_err(Error::Store)
    }

    /// Drops the summary of `block` and every summary that covers or follows it at its size and
    /// above, so the tree stays whole; the memories stay. Returns how many summaries went.
    pub fn forget(&mut self, bank: &str, block: Block) -> rusqlite::Result<usize> {
        let tx = self.write()?;
        let saved: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM summaries WHERE bank = ?1 AND size = ?2 AND idx = ?3)",
            params![bank, block.size() as i64, block.index() as i64],
            |row| row.get(0),
        )?;
        if !saved {
            return Ok(0);
        }
        let gone = tx.execute(
            &format!("DELETE FROM summaries WHERE {FORGOTTEN}"),
            params![bank, block.size() as i64, block.lo() as i64],
        )?;
        tx.commit()?;
        Ok(gone)
    }

    /// The summaries [`Store::forget`] would drop for `block`, smallest first, then oldest.
    pub fn forgets(&self, bank: &str, block: Block) -> rusqlite::Result<Vec<Block>> {
        let mut statement = self.db.prepare(&format!(
            "SELECT size, idx FROM summaries WHERE {FORGOTTEN} ORDER BY size, idx"
        ))?;
        statement
            .query_map(
                params![bank, block.size() as i64, block.lo() as i64],
                |row| summary_block(row.get(0)?, row.get(1)?),
            )?
            .collect()
    }

    /// Every bank's name, in order.
    pub fn banks(&self) -> rusqlite::Result<Vec<String>> {
        let mut statement = self.db.prepare("SELECT name FROM banks ORDER BY name")?;
        statement.query_map([], |row| row.get(0))?.collect()
    }

    pub fn is_empty(&self, bank: &str) -> rusqlite::Result<bool> {
        self.db.query_row(
            "SELECT NOT EXISTS (SELECT 1 FROM memories WHERE bank = ?1)
                AND NOT EXISTS (SELECT 1 FROM summaries WHERE bank = ?1)",
            [bank],
            |row| row.get(0),
        )
    }

    /// Loads `contents` into the bank, keeping every id. Memory `i` goes in, then each summary
    /// of a block that ends with it, smallest first: the order the summaries were written in,
    /// so `seq` reads as if the bank had been used all along. A summary [`admit`] turns down
    /// rolls the whole import back.
    pub fn import(
        &mut self,
        bank: &str,
        contents: &Contents,
        stamp: Stamp,
    ) -> Result<(), Error<rusqlite::Error>> {
        let tx = self.write().map_err(Error::Store)?;
        set_knobs(&tx, bank, &contents.knobs).map_err(Error::Store)?;
        let mut summaries = contents.summaries.iter().collect::<Vec<_>>();
        summaries.sort_by_key(|(block, _)| (block.end(), block.size()));
        let mut summaries = summaries.into_iter().peekable();
        for (id, (date, text)) in contents.memories.iter().enumerate() {
            append(&tx, bank, *date, text, None, stamp).map_err(Error::Store)?;
            while let Some((block, text)) = summaries.next_if(|(b, _)| b.end() == id as u64 + 1) {
                summarize(&tx, bank, *block, text, stamp)?;
            }
        }
        if let Some((block, _)) = summaries.next() {
            let len = contents.memories.len() as u64;
            return Err(Refusal::Incomplete { block: *block, len }.into());
        }
        tx.commit().map_err(Error::Store)
    }

    pub fn export(&self, bank: &str, knobs: Knobs) -> rusqlite::Result<Contents> {
        let mut memories = Vec::new();
        self.read(bank).each_memory(|memory| {
            memories.push((memory.date, memory.text));
            Ok(())
        })?;
        let mut statement = self
            .db
            .prepare("SELECT size, idx, text FROM summaries WHERE bank = ?1 ORDER BY size, idx")?;
        let summaries = statement
            .query_map([bank], |row| {
                let block = summary_block(row.get(0)?, row.get(1)?)?;
                Ok((block, stored(row.get_ref(2)?.as_str()?)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Contents {
            knobs,
            memories,
            summaries,
        })
    }

    fn write(&mut self) -> rusqlite::Result<Transaction<'_>> {
        self.db
            .transaction_with_behavior(TransactionBehavior::Immediate)
    }
}

fn set_knobs(db: &Connection, bank: &str, knobs: &Knobs) -> rusqlite::Result<()> {
    db.execute(
        "UPDATE banks SET wake_lines = ?2, entry_bytes = ?3, part_bytes = ?4, part_lines = ?5
         WHERE name = ?1",
        params![
            bank,
            knobs.wake_lines as i64,
            knobs.entry_bytes as i64,
            knobs.part_bytes as i64,
            knobs.part_lines as i64
        ],
    )?;
    Ok(())
}

fn next_seq(db: &Connection, bank: &str) -> rusqlite::Result<i64> {
    db.query_row(
        "UPDATE banks SET seq = seq + 1 WHERE name = ?1 RETURNING seq",
        [bank],
        |row| row.get(0),
    )
}

/// Appends a memory. It takes the transaction so the id it picks and the memory it writes
/// commit together.
fn append(
    tx: &Transaction,
    bank: &str,
    date: Date,
    text: &Entry,
    request: Option<&str>,
    stamp: Stamp,
) -> rusqlite::Result<MemoryId> {
    let id = Reader {
        db: tx,
        bank,
        mark: None,
    }
    .memory_count()?;
    let seq = next_seq(tx, bank)?;
    tx.execute(
        "INSERT INTO memories (bank, id, date, text, seq, at, source, request)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            bank,
            id as i64,
            date.to_string(),
            text.as_str(),
            seq,
            stamp.at,
            stamp.source,
            request
        ],
    )?;
    Ok(MemoryId(id))
}

/// Saves a summary [`admit`] accepts. It takes the transaction so the check and the write
/// commit together.
fn summarize(
    tx: &Transaction,
    bank: &str,
    block: Block,
    text: &Entry,
    stamp: Stamp,
) -> Result<(), Error<rusqlite::Error>> {
    let reader = Reader {
        db: tx,
        bank,
        mark: None,
    };
    admit(&reader, block)?;
    let seq = next_seq(tx, bank).map_err(Error::Store)?;
    tx.execute(
        "INSERT INTO summaries (bank, size, idx, text, seq, at, source)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            bank,
            block.size() as i64,
            block.index() as i64,
            text.as_str(),
            seq,
            stamp.at,
            stamp.source
        ],
    )
    .map_err(Error::Store)?;
    Ok(())
}

/// A read of one bank. With a `mark`, it sees only the memories and summaries whose `seq` is at
/// most the mark; without one, everything.
pub struct Reader<'a> {
    db: &'a Connection,
    bank: &'a str,
    mark: Option<i64>,
}

impl Reader<'_> {
    /// Hands every memory to `each`, oldest first, without holding the log.
    pub fn each_memory(
        &self,
        mut each: impl FnMut(Memory) -> rusqlite::Result<()>,
    ) -> rusqlite::Result<()> {
        let mut statement = self
            .db
            .prepare("SELECT id, date, text FROM memories WHERE bank = ?1 ORDER BY id")?;
        let mut rows = statement.query([self.bank])?;
        while let Some(row) = rows.next()? {
            each(memory(
                row.get(0)?,
                row.get_ref(1)?.as_str()?,
                row.get_ref(2)?.as_str()?,
            )?)?;
        }
        Ok(())
    }

    /// Hands every memory and who wrote it to `each`, newest first: every one, or only those
    /// `source` wrote.
    pub fn each_written(
        &self,
        source: Option<&str>,
        mut each: impl FnMut(Memory, Written) -> rusqlite::Result<()>,
    ) -> rusqlite::Result<()> {
        let mut statement = self.db.prepare(
            "SELECT id, date, text, at, source FROM memories
             WHERE bank = ?1 AND seq <= ?2 AND (?3 IS NULL OR source = ?3) ORDER BY id DESC",
        )?;
        let mut rows = statement.query(params![self.bank, self.seq_limit(), source])?;
        while let Some(row) = rows.next()? {
            let memory = memory(
                row.get(0)?,
                row.get_ref(1)?.as_str()?,
                row.get_ref(2)?.as_str()?,
            )?;
            each(memory, written(row, 3)?)?;
        }
        Ok(())
    }

    /// Who wrote each memory, by how many memories each one wrote, most first.
    pub fn sources(&self) -> rusqlite::Result<Vec<(String, u64)>> {
        let mut statement = self.db.prepare(
            "SELECT source, count(*) FROM memories WHERE bank = ?1 AND seq <= ?2
             GROUP BY source ORDER BY count(*) DESC, source",
        )?;
        statement
            .query_map(params![self.bank, self.seq_limit()], |row| {
                Ok((row.get(0)?, row.get::<_, i64>(1)? as u64))
            })?
            .collect()
    }

    /// Who wrote the memory or the summary of `span`, and when, if it is written.
    pub fn written(&self, span: Span) -> rusqlite::Result<Option<Written>> {
        let found = match span {
            Span::Memory(id) => self.db.query_row(
                "SELECT at, source FROM memories WHERE bank = ?1 AND id = ?2 AND seq <= ?3",
                params![self.bank, id.0 as i64, self.seq_limit()],
                |row| written(row, 0),
            ),
            Span::Block(block) => self.db.query_row(
                "SELECT at, source FROM summaries
                 WHERE bank = ?1 AND size = ?2 AND idx = ?3 AND seq <= ?4",
                params![
                    self.bank,
                    block.size() as i64,
                    block.index() as i64,
                    self.seq_limit()
                ],
                |row| written(row, 0),
            ),
        };
        found.optional()
    }

    /// The memory or summary written last, by whom and when.
    pub fn last_written(&self) -> rusqlite::Result<Option<Written>> {
        self.db
            .query_row(
                "SELECT at, source FROM (
                     SELECT at, source, seq FROM memories WHERE bank = ?1
                     UNION ALL SELECT at, source, seq FROM summaries WHERE bank = ?1
                 ) WHERE seq <= ?2 ORDER BY seq DESC LIMIT 1",
                params![self.bank, self.seq_limit()],
                |row| written(row, 0),
            )
            .optional()
    }

    pub fn summary_count(&self) -> rusqlite::Result<u64> {
        self.db.query_row(
            "SELECT count(*) FROM summaries WHERE bank = ?1 AND seq <= ?2",
            params![self.bank, self.seq_limit()],
            |row| Ok(row.get::<_, i64>(0)? as u64),
        )
    }

    fn seq_limit(&self) -> i64 {
        self.mark.unwrap_or(i64::MAX)
    }
}

impl Snapshot for Reader<'_> {
    type Error = rusqlite::Error;

    fn mark(&self) -> rusqlite::Result<u64> {
        match self.mark {
            Some(mark) => Ok(mark as u64),
            None => self.db.query_row(
                "SELECT seq FROM banks WHERE name = ?1",
                [self.bank],
                |row| Ok(row.get::<_, i64>(0)? as u64),
            ),
        }
    }

    /// The memories within a mark are always the first ones, so counting them gives the next id.
    fn memory_count(&self) -> rusqlite::Result<u64> {
        let count: i64 = match self.mark {
            None => self.db.query_row(
                "SELECT coalesce(max(id) + 1, 0) FROM memories WHERE bank = ?1",
                [self.bank],
                |row| row.get(0),
            )?,
            Some(mark) => self.db.query_row(
                "SELECT count(*) FROM memories WHERE bank = ?1 AND seq <= ?2",
                params![self.bank, mark],
                |row| row.get(0),
            )?,
        };
        Ok(count as u64)
    }

    fn memory(&self, id: MemoryId) -> rusqlite::Result<Memory> {
        self.db.query_row(
            "SELECT date, text FROM memories WHERE bank = ?1 AND id = ?2",
            params![self.bank, id.0 as i64],
            |row| {
                memory(
                    id.0 as i64,
                    row.get_ref(0)?.as_str()?,
                    row.get_ref(1)?.as_str()?,
                )
            },
        )
    }

    fn summary(&self, block: Block) -> rusqlite::Result<Option<Entry>> {
        self.db
            .query_row(
                "SELECT text FROM summaries
                 WHERE bank = ?1 AND size = ?2 AND idx = ?3 AND seq <= ?4",
                params![
                    self.bank,
                    block.size() as i64,
                    block.index() as i64,
                    self.seq_limit()
                ],
                |row| stored(row.get_ref(0)?.as_str()?),
            )
            .optional()
    }

    fn level_len(&self, size: u64) -> rusqlite::Result<u64> {
        self.db.query_row(
            "SELECT count(*) FROM summaries WHERE bank = ?1 AND size = ?2 AND seq <= ?3",
            params![self.bank, size as i64, self.seq_limit()],
            |row| Ok(row.get::<_, i64>(0)? as u64),
        )
    }
}

fn memory(id: i64, date: &str, text: &str) -> rusqlite::Result<Memory> {
    Ok(Memory {
        id: MemoryId(id as u64),
        date: date
            .parse()
            .map_err(|error| corrupt(format!("memory #{id}: {error}")))?,
        text: stored(text)?,
    })
}

fn written(row: &rusqlite::Row, at: usize) -> rusqlite::Result<Written> {
    Ok(Written {
        at: row.get(at)?,
        source: row.get(at + 1)?,
    })
}

fn summary_block(size: i64, index: i64) -> rusqlite::Result<Block> {
    Block::new(index as u64 * size as u64, size as u64)
        .map_err(|error| corrupt(format!("summary {size}/{index}: {error}")))
}

fn stored(text: &str) -> rusqlite::Result<Entry> {
    Entry::stored(text).map_err(|error| corrupt(error.to_string()))
}

fn corrupt(what: String) -> rusqlite::Error {
    let why = format!("corrupt row: {what}");
    rusqlite::Error::FromSqlConversionFailure(0, rusqlite::types::Type::Text, why.into())
}
