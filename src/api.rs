//! The HTTP API between `mnemosyned` and its clients.
//!
//! Every route lives under `/v1/banks/{bank}`. Most replies are plain text, written for the
//! agent that runs the command: 2xx carries the reply, 4xx a refusal that says what to run
//! instead, 5xx a failure of the store. The routes marked JSON are for programs.
//!
//! | Method | Path                    | Body       | Reply                                      |
//! |--------|-------------------------|------------|--------------------------------------------|
//! | GET    | `/v1/hello`             |            | JSON: who asks and what it may do, [`Hello`] |
//! | GET    | `/v1/banks`             |            | JSON: every bank, as [`BankRow`]s          |
//! | PUT    | `/v1/banks/{bank}`      |            | 201 created, 200 already there             |
//! | GET    | `…/wake`                |            | the wake document, see [`WakeQuery`]       |
//! | POST   | `…/notes`               | [`Note`]   | the memories' ids, news, a compression     |
//! | GET    | `…/news?since=`         |            | what others wrote                          |
//! | GET    | `…/nap`                 |            | the next compression, if one is free       |
//! | POST   | `…/naps`                | [`Nap`]    | saved, and the next compression            |
//! | GET    | `…/zoom?range=`         |            | the range in at most 16 pieces             |
//! | POST   | `…/recall`              | [`Search`] | the newest matching memories               |
//! | POST   | `…/forget`              | [`Forget`] | how many summaries went                    |
//! | GET    | `…/config`              |            | the knobs                                  |
//! | POST   | `…/config`              | [`Config`] | the knobs after the settings               |
//! | GET    | `…/status`              |            | the bank, who asks and who else is active  |
//! | GET    | `…/rows?after=`         |            | JSON: [`Rows`] written after a mark        |
//! | GET    | `…/live?after=`         |            | an event stream of [`Rows`] as they come   |
//! | POST   | `…/import`              | [`Rows`]   | how much was imported                      |
//! | POST   | `/auth/login`           | [`Login`]  | a session cookie                           |
//! | POST   | `/auth/logout`          |            | the session or the browser's pass ended    |
//!
//! A server with a public address has doors for whoever is off its tailnet, which
//! [`crate::auth::doors`] describes. The first four answer a tailnet node, or say so to
//! everyone else:
//!
//! | Method | Path                    | Body       | Reply                                      |
//! |--------|-------------------------|------------|--------------------------------------------|
//! | GET    | `/auth/connect?…`       |            | JSON: the app that asks, [`Asked`]         |
//! | POST   | `/auth/connect`         | [`Answer`] | JSON: where the browser goes, [`Go`]       |
//! | GET    | `/auth/passes`          |            | JSON: who is let in, as [`PassRow`]s       |
//! | DELETE | `/auth/passes/{id}`     |            | 204, the pass ended                        |
//! | GET    | `/auth/enter`           |            | to the tailnet's `/auth/pass`, back to `/auth/return`, signed in |
//! | GET    | `/oauth/authorize?…`    |            | to the page that asks someone              |
//! | POST   | `/oauth/token`          | a form     | JSON: the next tokens                      |
//! | GET    | `/.well-known/oauth-…`  |            | JSON: OAuth's metadata                     |
//!
//! `GET /healthz` answers `ok`, and `/mcp/{bank}` serves the same bank as MCP tools, through the
//! same access gate (see [`crate::mcp`]). Nap, note, forget, setting the config and import are
//! writes, the rest are reads, and the server's access mode says who may do which. A caller
//! proves who it is with `Authorization: Bearer <token>` or the session cookie `/auth/login`
//! sets, and the server records who wrote what by that. What it says of itself in the
//! [`AGENT`], [`PROJECT`] and [`SESSION`] headers is recorded beside it. The [`PROGRAM`] header
//! says what the client was invoked as, so replies name commands that run.
//!
//! A wake that ends the document, a nap without arguments, a note and a saved summary may hand
//! out a compression. Each block is handed to one caller at a time, for a while.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::auth::doors::Ask;
use crate::core::Knobs;

/// What the client was invoked as. Replies start every command they name with it.
pub const PROGRAM: &str = "mnemosyne-program";
/// The agent program the client runs in.
pub const AGENT: &str = "mnemosyne-agent";
/// The repository the agent works in.
pub const PROJECT: &str = "mnemosyne-project";
/// The agent's conversation.
pub const SESSION: &str = "mnemosyne-session";

/// A header on the refusal of a caller that is off the server's tailnet.
pub const OFF_TAILNET: &str = "mnemosyne-off-tailnet";

/// New memories, saved all or none. A retry with the same `request` returns the first ones' ids
/// and writes nothing.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Note {
    pub texts: Vec<String>,
    pub request: Uuid,
    /// When it was written, in unix milliseconds, if the client had to keep it for a while.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub at: Option<i64>,
}

/// Who a browser is to the server, in `GET /v1/hello`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Hello {
    pub version: String,
    pub reads: bool,
    pub writes: bool,
    /// Whether the server takes a password at `/auth/login`.
    pub password: bool,
    /// Where a browser off the tailnet can sign in, if the server lets it.
    pub doors: Option<DoorsAt>,
    /// Whether it was let in by a session or a pass, which it can end at `/auth/logout`.
    pub session: bool,
    /// Whether it may say who else is let in.
    pub node: bool,
    /// Why it may not read, when it may not.
    pub refusal: Option<String>,
}

/// The addresses a browser signs in between: it starts at `/auth/enter` on the site, and answers
/// an app at `/-/connect` on the tailnet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DoorsAt {
    pub site: String,
    pub tailnet: String,
}

/// What an app asks for, as the page puts it to someone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    pub app: String,
    /// The host that gets the answer.
    pub host: String,
    pub bank: String,
    /// The tailnet node that asks, which is one that may answer.
    pub node: Option<String>,
    /// Where on the tailnet everyone else has to take the question.
    pub tailnet: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum May {
    Read,
    /// Read and write.
    Write,
}

/// Someone's answer to an app: what it may do, or nothing at all.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answer {
    pub ask: Ask,
    pub allow: Option<May>,
}

/// Where the browser goes with the answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Go {
    pub to: String,
}

/// A browser or an app that was let in from off the tailnet. An app has a name and a bank.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PassRow {
    pub id: i64,
    pub app: Option<String>,
    pub bank: Option<String>,
    pub writes: bool,
    /// The node that let it in.
    pub node: String,
    /// When it was let in, was last here and has to be let in again, in unix milliseconds.
    pub made: i64,
    pub seen: i64,
    pub ends: i64,
}

/// Signing in with the server's password.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Login {
    pub password: String,
}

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

/// Which of the wake document to print: `part` of it, every part with `all`, or a coarser one
/// that takes `fit` bytes. A `part` past the first is read at the `mark` the one before names.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct WakeQuery {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub part: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mark: Option<u64>,
    #[serde(default)]
    pub all: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fit: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ZoomQuery {
    pub range: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct NewsQuery {
    /// The first memory to read, instead of the first one this session has not seen.
    pub since: Option<u64>,
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
pub struct After {
    /// The mark the caller has everything up to.
    #[serde(default)]
    pub after: u64,
}

/// A search over memories. Every term has to match, each a case-insensitive regex.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Search {
    pub terms: Vec<String>,
    /// The first and last memory or day to search, as an id or `YYYY-MM-DD`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub since: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub until: Option<String>,
    /// Part of the name of the node or agent that wrote it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub by: Option<String>,
    /// Part of the name of the project it was written in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// How many memories to answer with, at most.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit: Option<usize>,
}

/// One bank in `GET /v1/banks`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BankRow {
    pub name: String,
    pub memories: u64,
    pub summaries: u64,
    /// Blocks with no summary yet.
    pub waiting: u64,
    /// When anything was last written, in unix milliseconds.
    pub last: Option<i64>,
}

/// What a bank gained past a mark, or all of it: what a replica follows, `mnem export` writes
/// and `mnem import` reads.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rows {
    pub bank: String,
    /// When the bank was created, in unix milliseconds. A replica of another epoch is of another
    /// bank that had the name, and starts over.
    pub epoch: i64,
    /// The mark these rows reach.
    pub mark: u64,
    pub knobs: Knobs,
    /// Whoever wrote these rows.
    pub origins: Vec<OriginRow>,
    /// By id.
    pub memories: Vec<MemoryRow>,
    /// By size, then by position. One with no text was forgotten.
    pub summaries: Vec<SummaryRow>,
}

/// `[id, node, agent, project, session]`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OriginRow(pub i64, pub String, pub String, pub String, pub String);

/// `[id, date, at, origin, text]`, with `at` in unix milliseconds where it is known.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryRow(pub u64, pub String, pub Option<i64>, pub i64, pub String);

/// `[first memory, size, at, origin, text]`
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SummaryRow(
    pub u64,
    pub u64,
    pub Option<i64>,
    pub i64,
    pub Option<String>,
);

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
