//! Which compressions are out with an agent right now, so parallel agents get different ones.
//!
//! A lease is advisory and lives in memory only. Any agent may still save any block; the
//! store's admission check keeps the first summary and refuses the rest. A lease only spares
//! a second agent from writing a summary the first one is already writing.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::core::Block;

pub struct Leases {
    ttl: Duration,
    until: HashMap<(String, Block), Instant>,
}

impl Leases {
    pub fn new(ttl: Duration) -> Self {
        Self {
            ttl,
            until: HashMap::new(),
        }
    }

    /// Leases the first of `ready` that holds no live lease, if any.
    pub fn take(&mut self, bank: &str, ready: &[Block], now: Instant) -> Option<Block> {
        self.until.retain(|_, until| *until > now);
        let block = *ready
            .iter()
            .find(|block| !self.until.contains_key(&(bank.to_owned(), **block)))?;
        self.until.insert((bank.to_owned(), block), now + self.ttl);
        Some(block)
    }

    /// Every block of `bank` out on a lease at `now`, oldest first, with when its lease ends.
    pub fn live(&self, bank: &str, now: Instant) -> Vec<(Block, Instant)> {
        let mut live: Vec<_> = self
            .until
            .iter()
            .filter(|((of, _), until)| of == bank && **until > now)
            .map(|((_, block), until)| (*block, *until))
            .collect();
        live.sort_by_key(|(block, _)| (block.size(), block.lo()));
        live
    }

    pub fn release(&mut self, bank: &str, block: Block) {
        self.until.remove(&(bank.to_owned(), block));
    }
}
