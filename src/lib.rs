//! One memory for every agent on every machine.
//!
//! `mnemosyned` keeps every memory in one SQLite database and serves it over HTTP, to `mnem`,
//! the command agents run against it, and to MCP clients through [`mcp`]. [`core`] holds the
//! memory model and every reply's text, with no IO.

pub mod api;
pub mod auth;
pub mod client;
pub mod clock;
pub mod core;
pub mod identity;
mod lease;
pub mod local;
pub mod mcp;
pub mod optmem;
pub mod server;
pub mod service;
mod sessions;
pub mod store;
