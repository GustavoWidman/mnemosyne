//! The memory model, with no IO: an append-only log of one-line memories, a binary tree of
//! summaries over it, and the text of every reply.

mod block;
mod entry;
mod memory;
mod page;
mod refusal;
mod render;
mod snapshot;
mod tree;
mod voice;

pub use block::{Block, BlockError, Span};
pub use entry::{Entry, EntryError, Knobs};
pub use memory::{Date, DateError, Memory, MemoryId};
pub use page::paginate;
pub use refusal::{Error, Refusal};
pub use render::View;
pub use snapshot::{InMemory, Snapshot, admit, next_nap};
pub use tree::{cover, pending, pending_count};
pub use voice::{Command, Voice};
