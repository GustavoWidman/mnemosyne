use super::{Block, Range};

/// How a reply phrases the command it asks the reader to run next.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Voice {
    /// A shell command, starting with `program`: `mnem wake 2 861`.
    Cli { program: String },
    /// An MCP tool call: `wake(part=2, mark=861)`. A command no tool serves names the `mnem`
    /// command that does it.
    Mcp,
}

/// A follow-up a reply names. CLI subcommands and MCP tools carry these names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Init,
    /// Print how an agent uses the memory.
    Instructions,
    /// Read the memory from the start, as it is now.
    Wake,
    /// Read part `part` of the wake document at `mark`.
    WakePart {
        part: usize,
        mark: u64,
    },
    Note,
    /// Read what others wrote, from this memory on.
    News(Option<u64>),
    /// Get the prompt for the next block to compress.
    NextNap,
    /// Save the summary of a block.
    Nap(Block),
    /// Open a block or any range into its pieces.
    Zoom(Range),
    Recall,
}

const LINE: &str = "<one line>";
const WORDS: &str = "<words>";

impl Voice {
    pub fn say(&self, command: Command) -> String {
        match self {
            Self::Cli { program } => {
                let args = match command {
                    Command::Init => "init".to_owned(),
                    Command::Instructions => "instructions".to_owned(),
                    Command::Wake => "wake".to_owned(),
                    Command::WakePart { part, mark } => format!("wake {part} {mark}"),
                    Command::Note => format!("note \"{LINE}\""),
                    Command::News(None) => "news".to_owned(),
                    Command::News(Some(since)) => format!("news {since}"),
                    Command::NextNap => "nap".to_owned(),
                    Command::Nap(block) => format!("nap {block} \"{LINE}\""),
                    Command::Zoom(range) => format!("zoom {range}"),
                    Command::Recall => format!("recall {WORDS}"),
                };
                format!("{program} {args}")
            }
            Self::Mcp => match command {
                Command::Init => "mnem init".to_owned(),
                Command::Instructions => "mnem instructions".to_owned(),
                Command::Wake => "wake()".to_owned(),
                Command::WakePart { part, mark } => format!("wake(part={part}, mark={mark})"),
                Command::Note => format!("note(text=\"{LINE}\")"),
                Command::News(None) => "news()".to_owned(),
                Command::News(Some(since)) => format!("news(since={since})"),
                Command::NextNap => "nap()".to_owned(),
                Command::Nap(block) => format!("nap(block=\"{block}\", text=\"{LINE}\")"),
                Command::Zoom(range) => format!("zoom(range=\"{range}\")"),
                Command::Recall => format!("recall(query=\"{WORDS}\")"),
            },
        }
    }
}
