//! Sessions from signing in with the password. Each is a random id in a cookie; the server keeps
//! the id's SHA-256 and when it ends, in memory, so a restart signs everyone out.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use sha2::{Digest, Sha256};

use super::token::hex;

pub const LIFETIME: Duration = Duration::from_secs(7 * 24 * 60 * 60);

#[derive(Debug, Default)]
pub struct Sessions(Mutex<HashMap<[u8; 32], Instant>>);

impl Sessions {
    /// A new session from `now`, by its id.
    pub fn start(&self, now: Instant) -> Result<String, String> {
        let mut bytes = [0; 32];
        getrandom::fill(&mut bytes).map_err(|error| format!("no randomness: {error}"))?;
        let id = hex(&bytes);
        let mut live = self.lock();
        live.retain(|_, ends| *ends > now);
        live.insert(digest(&id), now + LIFETIME);
        Ok(id)
    }

    pub fn live(&self, id: &str, now: Instant) -> bool {
        self.lock().get(&digest(id)).is_some_and(|ends| *ends > now)
    }

    pub fn end(&self, id: &str) {
        self.lock().remove(&digest(id));
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<[u8; 32], Instant>> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

fn digest(id: &str) -> [u8; 32] {
    Sha256::digest(id.as_bytes()).into()
}
