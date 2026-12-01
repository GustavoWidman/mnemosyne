use super::Block;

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
    /// Get the prompt for the next block to compress.
    NextNap,
    /// Save the summary of a block.
    Nap(Block),
    /// Open a block into its two halves.
    Zoom(Block),
    Recall,
}

const LINE: &str = "<one line>";
const PATTERN: &str = "<pattern>";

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
                    Command::NextNap => "nap".to_owned(),
                    Command::Nap(block) => format!("nap {block} \"{LINE}\""),
                    Command::Zoom(block) => format!("zoom {block}"),
                    Command::Recall => format!("recall \"{PATTERN}\""),
                };
                format!("{program} {args}")
            }
            Self::Mcp => match command {
                Command::Init => "mnem init".to_owned(),
                Command::Instructions => "mnem instructions".to_owned(),
                Command::Wake => "wake()".to_owned(),
                Command::WakePart { part, mark } => format!("wake(part={part}, mark={mark})"),
                Command::Note => format!("note(text=\"{LINE}\")"),
                Command::NextNap => "nap()".to_owned(),
                Command::Nap(block) => format!("nap(block=\"{block}\", text=\"{LINE}\")"),
                Command::Zoom(block) => format!("zoom(block=\"{block}\")"),
                Command::Recall => format!("recall(pattern=\"{PATTERN}\")"),
            },
        }
    }
}
