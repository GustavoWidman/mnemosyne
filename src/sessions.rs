//! Which agents are at work, and how far each has read, so a reply can tell one what the others
//! wrote. It lives in memory only: after a restart a session counts as having read up to the
//! last memory it wrote.

use std::collections::HashMap;
use std::time::Duration;

use crate::core::Origin;

/// How long after its last request a session is forgotten.
const KEPT: Duration = Duration::from_secs(24 * 60 * 60);

#[derive(Clone, Debug)]
pub struct Seen {
    pub origin: Origin,
    /// Its last request, in unix milliseconds.
    pub at: i64,
    /// The first memory it has not read, in a wake or the news.
    read: Option<u64>,
    /// The first memory no reply to a note told it about.
    told: Option<u64>,
}

/// By bank and session.
#[derive(Debug, Default)]
pub struct Sessions(HashMap<(String, String), Seen>);

impl Sessions {
    /// Records a request from `origin` at `at`, which showed it every memory before `read` if
    /// that is given. An origin that names no session leaves no trace.
    pub fn saw(&mut self, bank: &str, origin: &Origin, read: Option<u64>, at: i64) {
        if let Some(seen) = self.touch(bank, origin, at) {
            seen.read = seen.read.max(read);
        }
    }

    /// Records a note from `origin` at `at`, whose reply told it what its project gained before
    /// `told`.
    pub fn told(&mut self, bank: &str, origin: &Origin, told: u64, at: i64) {
        if let Some(seen) = self.touch(bank, origin, at) {
            seen.told = seen.told.max(Some(told));
        }
    }

    /// The first memory `origin`'s session has not read, if it is known.
    pub fn read(&self, bank: &str, origin: &Origin) -> Option<u64> {
        self.get(bank, origin)?.read
    }

    /// The first memory `origin`'s session has neither read nor been told about.
    pub fn next(&self, bank: &str, origin: &Origin) -> Option<u64> {
        let seen = self.get(bank, origin)?;
        seen.read.max(seen.told)
    }

    /// Every session with a request since `since`, the latest first.
    pub fn active(&self, bank: &str, since: i64) -> Vec<Seen> {
        let mut active: Vec<Seen> = self
            .0
            .iter()
            .filter(|((of, _), seen)| of == bank && seen.at >= since)
            .map(|(_, seen)| seen.clone())
            .collect();
        active.sort_by_key(|seen| std::cmp::Reverse(seen.at));
        active
    }

    fn get(&self, bank: &str, origin: &Origin) -> Option<&Seen> {
        self.0.get(&(bank.to_owned(), origin.session.clone()))
    }

    fn touch(&mut self, bank: &str, origin: &Origin, at: i64) -> Option<&mut Seen> {
        if origin.session.is_empty() {
            return None;
        }
        self.0
            .retain(|_, seen| at - seen.at < KEPT.as_millis() as i64);
        let key = (bank.to_owned(), origin.session.clone());
        let seen = self.0.entry(key).or_insert_with(|| Seen {
            origin: origin.clone(),
            at,
            read: None,
            told: None,
        });
        seen.origin.clone_from(origin);
        seen.at = at;
        Some(seen)
    }
}
