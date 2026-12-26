//! Passes: what the tailnet gives a browser or an app to get in with from anywhere else. A pass
//! says who it is for, what it may do and which node said yes, and it works through keys: a
//! browser holds one for a week, an app an access token for an hour and a refresh token to trade
//! for the next pair. The database holds the SHA-256 of each key, so reading it opens nothing.

use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};

use super::token::{digest, secret};
use crate::api::BankName;
use crate::store::own;

const MINUTE: i64 = 60 * 1000;
const DAY: i64 = 24 * 60 * MINUTE;

/// How long a browser stays signed in, in milliseconds.
pub const BROWSER: i64 = 7 * DAY;
/// How long an access token lasts, in milliseconds.
pub const ACCESS: i64 = 60 * MINUTE;
/// How long an app may stay away and still trade its refresh token, in milliseconds.
const REFRESH: i64 = 90 * DAY;
/// How long a refresh token may still be traded once an answer to it is in use: an app that sends
/// two requests at once trades it twice.
const TWICE: i64 = MINUTE;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS passes (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    app TEXT,
    bank TEXT,
    writes INTEGER NOT NULL,
    node TEXT NOT NULL,
    made INTEGER NOT NULL,
    seen INTEGER NOT NULL
) STRICT;
CREATE TABLE IF NOT EXISTS keys (
    hash BLOB PRIMARY KEY,
    pass INTEGER NOT NULL REFERENCES passes (id) ON DELETE CASCADE,
    refreshes INTEGER NOT NULL,
    parent BLOB,
    used INTEGER,
    reached INTEGER,
    ends INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS keys_by_pass ON keys (pass);
CREATE INDEX IF NOT EXISTS keys_by_parent ON keys (parent);
";

const PASS: &str = "SELECT id, app, bank, writes, node, made, seen,
    (SELECT max(ends) FROM keys WHERE pass = passes.id) FROM passes";

/// Who a pass is for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Holder {
    /// A browser that signed in to the dashboard. It reads, and never writes.
    Browser,
    /// An app that uses one bank over MCP.
    App {
        name: String,
        bank: BankName,
        writes: bool,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pass {
    pub id: i64,
    pub holder: Holder,
    /// The tailnet node that let the holder in.
    pub node: String,
    /// In unix milliseconds, as the two below.
    pub made: i64,
    /// When it was last used, to the minute.
    pub seen: i64,
    /// When it ends if nothing renews it.
    pub ends: i64,
}

/// What an app gets for its code or its last refresh token.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Keys {
    pub access: String,
    pub refresh: String,
}

#[derive(Debug)]
pub struct Passes(Mutex<Connection>);

type Result<T> = rusqlite::Result<T>;

impl Passes {
    /// Opens the database at `path`, creating it when missing.
    pub fn open(path: &Path) -> Result<Self> {
        let db = own(path)?;
        db.pragma_update(None, "journal_mode", "wal")?;
        db.pragma_update(None, "foreign_keys", "on")?;
        db.execute_batch(SCHEMA)?;
        Ok(Self(Mutex::new(db)))
    }

    /// Lets in a browser that `node` signed in, by the key it gets.
    pub fn browser(&self, node: &str, now: i64) -> Result<String> {
        self.change(now, |tx| {
            let pass = add(tx, None, node, now)?;
            key(tx, pass, false, None, now + BROWSER)
        })
    }

    /// Lets in an app that `node` allowed to use `bank`.
    pub fn app(
        &self,
        name: &str,
        bank: &BankName,
        writes: bool,
        node: &str,
        now: i64,
    ) -> Result<Keys> {
        self.change(now, |tx| {
            let pass = add(tx, Some((name, bank, writes)), node, now)?;
            pair(tx, pass, None, now)
        })
    }

    /// The pass `key` works for. A refresh token works for none: it is only good for trading.
    pub fn holder(&self, key: &str, now: i64) -> Result<Option<Pass>> {
        let db = self.lock();
        let hash = digest(key);
        let mut found = db.prepare_cached(&format!(
            "{PASS} JOIN keys ON keys.pass = passes.id
             WHERE keys.hash = ?1 AND NOT keys.refreshes AND keys.ends > ?2"
        ))?;
        let Some(pass) = found.query_row(params![hash, now], pass).optional()? else {
            return Ok(None);
        };
        reach(&db, &hash, now)?;
        db.prepare_cached("UPDATE passes SET seen = ?2 WHERE id = ?1 AND seen < ?2 - ?3")?
            .execute(params![pass.id, now, MINUTE])?;
        Ok(Some(pass))
    }

    /// Trades the refresh token `refresh` of the app `name` for a new pair. One that was traded
    /// before is taken again as long as nobody used what it gave, since the answer may have got
    /// lost. After that somebody holds a stolen copy, and the pass ends. So it does when both of
    /// two answers to one token come back to be traded.
    pub fn trade(&self, refresh: &str, name: &str, now: i64) -> Result<Option<(Pass, Keys)>> {
        let hash = digest(refresh);
        self.change(now, |tx| {
            let traded = tx
                .query_row(
                    &format!(
                        "SELECT reached, EXISTS (SELECT 1 FROM keys AS twin
                             WHERE twin.parent = keys.parent AND twin.hash != keys.hash
                                 AND twin.refreshes AND twin.used IS NOT NULL), {}
                         JOIN keys ON keys.pass = passes.id
                         WHERE keys.hash = ?1 AND keys.refreshes AND app = ?2",
                        PASS.strip_prefix("SELECT ").expect("a query")
                    ),
                    params![hash, name],
                    |row| {
                        let reached: Option<i64> = row.get(0)?;
                        let again = reached.is_some_and(|at| now - at > TWICE);
                        Ok((again || row.get(1)?, pass_at(row, 2)?))
                    },
                )
                .optional()?;
            let Some((stolen, pass)) = traded else {
                return Ok(None);
            };
            if stolen {
                eprintln!("mnemosyned: two hold a refresh token of {name}; its pass ends");
                tx.execute("DELETE FROM passes WHERE id = ?1", [pass.id])?;
                return Ok(None);
            }
            reach(tx, &hash, now)?;
            let keys = pair(tx, pass.id, Some(hash), now)?;
            Ok(Some((pass, keys)))
        })
    }

    /// Every pass that still works, the newest first.
    pub fn list(&self, now: i64) -> Result<Vec<Pass>> {
        self.lock()
            .prepare(&format!(
                "{PASS} WHERE EXISTS (SELECT 1 FROM keys WHERE pass = passes.id AND ends > ?1)
                 ORDER BY id DESC"
            ))?
            .query_map([now], pass)?
            .collect()
    }

    /// Ends the pass `id`, and returns whether there was one.
    pub fn end(&self, id: i64) -> Result<bool> {
        let ended = self
            .lock()
            .execute("DELETE FROM passes WHERE id = ?1", [id])?;
        Ok(ended == 1)
    }

    /// Ends the pass `key` works for, if any.
    pub fn leave(&self, key: &str) -> Result<()> {
        self.lock().execute(
            "DELETE FROM passes WHERE id = (SELECT pass FROM keys WHERE hash = ?1)",
            [digest(key)],
        )?;
        Ok(())
    }

    fn change<T>(&self, now: i64, change: impl FnOnce(&Transaction<'_>) -> Result<T>) -> Result<T> {
        let mut db = self.lock();
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        sweep(&tx, now)?;
        let done = change(&tx)?;
        tx.commit()?;
        Ok(done)
    }

    fn lock(&self) -> MutexGuard<'_, Connection> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Notes that the key `hash` is in use, and with it that the answer that brought it arrived. The
/// token that was traded for it keeps that, since an access token is gone within the hour.
fn reach(db: &Connection, hash: &[u8; 32], now: i64) -> Result<()> {
    let first = db
        .prepare_cached("UPDATE keys SET used = ?2 WHERE hash = ?1 AND used IS NULL")?
        .execute(params![hash, now])?;
    if first == 1 {
        db.execute(
            "UPDATE keys SET reached = ?2 WHERE reached IS NULL
                 AND hash = (SELECT parent FROM keys WHERE hash = ?1)",
            params![hash, now],
        )?;
    }
    Ok(())
}

/// Drops the keys that ended, and the passes left with none.
fn sweep(tx: &Transaction<'_>, now: i64) -> Result<()> {
    tx.execute("DELETE FROM keys WHERE ends <= ?1", [now])?;
    tx.execute(
        "DELETE FROM passes WHERE NOT EXISTS (SELECT 1 FROM keys WHERE pass = passes.id)",
        [],
    )?;
    Ok(())
}

fn add(
    tx: &Transaction<'_>,
    app: Option<(&str, &BankName, bool)>,
    node: &str,
    now: i64,
) -> Result<i64> {
    let (name, bank, writes) = match app {
        Some((name, bank, writes)) => (Some(name), Some(bank.as_str()), writes),
        None => (None, None, false),
    };
    tx.execute(
        "INSERT INTO passes (app, bank, writes, node, made, seen) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
        params![name, bank, writes, node, now],
    )?;
    Ok(tx.last_insert_rowid())
}

/// An access and a refresh token. The refresh tokens given for one `parent` stay for as long as
/// the last of them, so that each can be held against the others.
fn pair(tx: &Transaction<'_>, pass: i64, parent: Option<[u8; 32]>, now: i64) -> Result<Keys> {
    tx.execute(
        "UPDATE keys SET ends = ?2 WHERE parent = ?1 AND refreshes",
        params![parent, now + REFRESH],
    )?;
    Ok(Keys {
        access: key(tx, pass, false, parent, now + ACCESS)?,
        refresh: key(tx, pass, true, parent, now + REFRESH)?,
    })
}

fn key(
    tx: &Transaction<'_>,
    pass: i64,
    refreshes: bool,
    parent: Option<[u8; 32]>,
    ends: i64,
) -> Result<String> {
    let key = secret().map_err(|error| rusqlite::Error::ToSqlConversionFailure(error.into()))?;
    tx.execute(
        "INSERT INTO keys (hash, pass, refreshes, parent, ends) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![digest(&key), pass, refreshes, parent, ends],
    )?;
    Ok(key)
}

fn pass(row: &Row<'_>) -> Result<Pass> {
    pass_at(row, 0)
}

/// The pass whose columns, those of [`PASS`], start at `at`.
fn pass_at(row: &Row<'_>, at: usize) -> Result<Pass> {
    let app: Option<String> = row.get(at + 1)?;
    let holder = match app {
        None => Holder::Browser,
        Some(name) => Holder::App {
            name,
            bank: row
                .get::<_, String>(at + 2)?
                .parse()
                .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?,
            writes: row.get(at + 3)?,
        },
    };
    Ok(Pass {
        id: row.get(at)?,
        holder,
        node: row.get(at + 4)?,
        made: row.get(at + 5)?,
        seen: row.get(at + 6)?,
        ends: row.get(at + 7)?,
    })
}
