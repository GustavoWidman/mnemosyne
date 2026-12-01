//! The password people sign in with, kept as an argon2id PHC string, and the limit on wrong
//! guesses.

use std::collections::VecDeque;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};

/// Wrong passwords let through per [`WINDOW`], across every caller.
pub const GUESSES: usize = 5;
pub const WINDOW: Duration = Duration::from_secs(60);

#[derive(Clone, Debug)]
pub struct Password(PasswordHash);

impl Password {
    /// A PHC string, as `mnemosyned password-hash` writes it.
    pub fn parse(phc: &str) -> Result<Self, String> {
        let hash = PasswordHash::new(phc.trim())
            .map_err(|error| format!("not an argon2 PHC string: {error}"))?;
        if !hash.algorithm.as_str().starts_with("argon2") {
            return Err(format!("{} is not an argon2 hash", hash.algorithm));
        }
        Ok(Self(hash))
    }

    /// Whether `attempt` is the password. Takes as long as argon2 does, so run it off the async
    /// threads.
    pub fn matches(&self, attempt: &str) -> bool {
        Argon2::default()
            .verify_password(attempt.as_bytes(), &self.0)
            .is_ok()
    }
}

/// `password` as an argon2id PHC string with a fresh salt.
pub fn hash(password: &str) -> Result<String, String> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|error| format!("cannot hash the password: {error}"))
}

/// Recent guesses that were wrong, or are still being checked.
#[derive(Debug, Default)]
pub struct Guesses(Mutex<VecDeque<Instant>>);

impl Guesses {
    /// Counts a guess at `now` as wrong until [`Guess::right`] says otherwise, or refuses it
    /// with how long until the oldest wrong one leaves the window.
    pub fn take(&self, now: Instant) -> Result<Guess<'_>, Duration> {
        let mut recent = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        while recent
            .front()
            .is_some_and(|at| now.duration_since(*at) >= WINDOW)
        {
            recent.pop_front();
        }
        if recent.len() >= GUESSES {
            return Err(WINDOW - now.duration_since(recent[0]));
        }
        recent.push_back(now);
        Ok(Guess {
            guesses: self,
            at: now,
        })
    }
}

/// A guess counted as wrong while it is checked.
pub struct Guess<'a> {
    guesses: &'a Guesses,
    at: Instant,
}

impl Guess<'_> {
    /// The guess was the password: it no longer counts.
    pub fn right(self) {
        let mut recent = self
            .guesses
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if let Some(at) = recent.iter().position(|at| *at == self.at) {
            recent.remove(at);
        }
    }
}
