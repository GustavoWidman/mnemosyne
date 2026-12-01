//! The HTTP API between `mnem` and `mnemosyned`.
//!
//! Every route lives under `/v1/banks/{bank}`. A reply is plain text, written for the agent
//! that runs the command: 2xx carries the reply, 4xx a refusal that says what to run instead,
//! 5xx a failure of the store. Only export answers with JSON.
//!
//! | Method | Path                    | Body       | Reply                                 |
//! |--------|-------------------------|------------|---------------------------------------|
//! | PUT    | `/v1/banks/{bank}`      |            | 201 created, 200 already there        |
//! | GET    | `…/wake?part=&t=`       |            | a part of the wake document           |
//! | POST   | `…/notes`               | [`Note`]   | the memory's id, maybe a compression  |
//! | GET    | `…/nap`                 |            | the next compression, if one is free  |
//! | POST   | `…/naps`                | [`Nap`]    | saved, and the next compression       |
//! | GET    | `…/zoom?block=`         |            | the block's two halves                |
//! | GET    | `…/recall?pattern=`     |            | the newest matching memories          |
//! | POST   | `…/forget`              | [`Forget`] | how many summaries went               |
//! | GET    | `…/config`              |            | the knobs                             |
//! | POST   | `…/config`              | [`Config`] | the knobs after the settings          |
//! | POST   | `…/import`              | [`Dump`]   | how much was imported                 |
//! | GET    | `…/export`              |            | a [`Dump`] as JSON                    |
//!
//! `GET /healthz` answers `ok`. Two request headers say who asks: [`PROGRAM`], what the
//! client was invoked as, so replies name commands that run; and [`SOURCE`], the machine.
//!
//! A wake that ends the document, a nap without arguments, a note and a saved summary may hand
//! out a compression. Each block is handed to one caller at a time, for a while.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::core::Knobs;

/// What the client was invoked as. Replies start every command they name with it.
pub const PROGRAM: &str = "mnemosyne-program";
/// The machine the client runs on, kept with every memory and summary it writes.
pub const SOURCE: &str = "mnemosyne-source";

/// A new memory. A retry with the same `request` returns the first one's id and writes nothing.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Note {
    pub text: String,
    /// The client's local date, `YYYY-MM-DD`.
    pub date: String,
    pub request: Uuid,
}

/// The summary of a block.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Nap {
    pub block: String,
    pub text: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Forget {
    pub block: String,
}

/// Settings to apply, each `NAME=VALUE`; an empty value restores the default.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    pub set: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WakeQuery {
    pub part: Option<usize>,
    pub t: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ZoomQuery {
    pub block: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RecallQuery {
    pub pattern: String,
}

/// A whole bank: memories in id order from 0, summaries by size then position.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dump {
    pub knobs: Knobs,
    pub memories: Vec<DumpMemory>,
    pub summaries: Vec<DumpSummary>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DumpMemory {
    pub date: String,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DumpSummary {
    pub block: String,
    pub text: String,
}

/// The name of a bank: 1 to 64 ASCII letters, digits, `.`, `_` or `-`, so it sits in a URL
/// path as written.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct BankName(String);

impl BankName {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for BankName {
    type Err = BankNameError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let allowed = |c: u8| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'_' | b'-');
        let fits = (1..=64).contains(&s.len()) && s.bytes().all(allowed) && s != "." && s != "..";
        fits.then(|| Self(s.to_owned())).ok_or(BankNameError)
    }
}

impl fmt::Display for BankName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BankNameError;

impl fmt::Display for BankNameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(
            "A bank name is 1 to 64 letters, digits, dots, dashes or underscores, like default.",
        )
    }
}

impl std::error::Error for BankNameError {}
