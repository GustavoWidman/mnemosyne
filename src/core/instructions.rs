use super::{Block, Command, MAX_ENTRY_BYTES, Voice};

/// How an agent uses the memory, naming each command in `voice`. The MCP server sends it at
/// initialize; `mnem instructions` prints it for an agent's standing instructions.
pub fn instructions(voice: &Voice) -> String {
    let say = |command| voice.say(command);
    let example = Block::new(0, 16).expect("0-15 is a block");
    format!(
        "You have a long-term memory that every agent on every machine shares. It outlives \
         this session.\n\
         \n\
         - Start every session with {wake}, before anything else, and read every part it \
         names until the line \"End of memory.\"\n\
         - Save each durable fact, decision and lesson as it comes up, as one line of at most \
         {MAX_ENTRY_BYTES} bytes: {note}. Do not save transient status, or what the memory \
         already holds.\n\
         - When a reply hands you a compression, do it before your next action and save it \
         with the command the reply names.\n\
         - For older memories, search with {recall}, or open a block the memory names, such \
         as #{example}, with {zoom}.\n\
         - Subagents never read or write the memory: they cannot judge what it already holds. \
         Tell every subagent you start not to use it.",
        wake = say(Command::Wake),
        note = say(Command::Note),
        recall = say(Command::Recall),
        zoom = say(Command::Zoom(example)),
    )
}
