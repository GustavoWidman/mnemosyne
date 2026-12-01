//! One memory for every agent on every machine.
//!
//! `mnemosyned` keeps every memory in one SQLite database and serves it over HTTP; `mnem` is
//! the command agents run against it. [`core`] holds the memory model and every reply's text,
//! with no IO.

pub mod api;
pub mod auth;
pub mod client;
pub mod core;
mod lease;
pub mod optmem;
pub mod server;
pub mod service;
pub mod store;
