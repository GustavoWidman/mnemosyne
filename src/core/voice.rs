use super::Block;

/// How a reply phrases the command it asks the reader to run next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Voice {
    /// A shell command, starting with `program`: `mnem wake 2 861`.
    Cli { program: String },
    /// An MCP tool call: `wake(part=2, t=861)`.
    Mcp,
}

/// A follow-up a reply names. CLI subcommands and MCP tools carry these names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Create the memory.
    Init,
    /// Read the memory from the start, at its current length.
    Wake,
    /// Read part `part` of the wake document as of `t` memories.
    WakePart { part: usize, t: u64 },
    /// Save a new memory.
    Note,
    /// Get the prompt for the next block to compress.
    NextNap,
    /// Save the summary of a block.
    Nap(Block),
    /// Open a block into its two halves.
    Zoom(Block),
    /// Search every memory.
    Recall,
}

const LINE: &str = "<one line>";
const PATTERN: &str = "<pattern>";

impl Voice {
    /// The exact text that runs `command`.
    pub fn say(&self, command: Command) -> String {
        match self {
            Self::Cli { program } => {
                let args = match command {
                    Command::Init => "init".to_owned(),
                    Command::Wake => "wake".to_owned(),
                    Command::WakePart { part, t } => format!("wake {part} {t}"),
                    Command::Note => format!("note \"{LINE}\""),
                    Command::NextNap => "nap".to_owned(),
                    Command::Nap(block) => format!("nap {block} \"{LINE}\""),
                    Command::Zoom(block) => format!("zoom {block}"),
                    Command::Recall => format!("recall \"{PATTERN}\""),
                };
                format!("{program} {args}")
            }
            Self::Mcp => match command {
                Command::Init => "init()".to_owned(),
                Command::Wake => "wake()".to_owned(),
                Command::WakePart { part, t } => format!("wake(part={part}, t={t})"),
                Command::Note => format!("note(text=\"{LINE}\")"),
                Command::NextNap => "nap()".to_owned(),
                Command::Nap(block) => format!("nap(block=\"{block}\", text=\"{LINE}\")"),
                Command::Zoom(block) => format!("zoom(block=\"{block}\")"),
                Command::Recall => format!("recall(pattern=\"{PATTERN}\")"),
            },
        }
    }
}
