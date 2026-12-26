//! The memory model, with no IO: an append-only log of one-line memories, a binary tree of
//! summaries over it, and the text of every reply.
//!
//! A store reads through [`Snapshot`] and checks writes with [`admit`]. The CLI and the MCP
//! server print what [`View`], [`Recall`], [`Refusal`] and [`instructions`] render, so both
//! say the same thing.

mod block;
mod entry;
mod gaps;
mod instructions;
mod knobs;
mod memory;
mod newest;
mod origin;
mod page;
mod recall;
mod refusal;
mod render;
mod snapshot;
mod tree;
mod voice;

pub use block::{Block, BlockError, Range, RangeError, Span};
pub use entry::{Entry, EntryError};
pub use gaps::{Gaps, Level};
pub use instructions::instructions;
pub use knobs::{Knob, KnobError, Knobs, MAX_ENTRY_BYTES};
pub use memory::{Date, DateError, Memory, MemoryId};
pub use newest::Newest;
pub use origin::Origin;
pub use page::paginate;
pub use recall::{Query, Recall};
pub use refusal::{Error, Refusal, plural};
pub use render::{Ending, Line, Part, View, attributed};
pub use snapshot::{InMemory, Snapshot, admit};
pub use tree::{cover, sizes, split};
pub use voice::{Command, Voice};
