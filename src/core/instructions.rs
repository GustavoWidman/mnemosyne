use super::{Block, Command, MAX_ENTRY_BYTES, Voice};

/// How an agent uses the memory, naming each command in `voice`. The MCP server sends it at
/// initialize; `mnem instructions` prints it for an agent's standing instructions.
pub fn instructions(voice: &Voice) -> String {
    let say = |command| voice.say(command);
    let example = Block::new(0, 16).expect("0-15 is a block");
    let quoting = match voice {
        Voice::Cli { program } => format!(
            " When the line holds quotes, `$` or backticks, send it on stdin, where the shell \
             leaves it alone: {program} note - <<'EOF'"
        ),
        Voice::Mcp => String::new(),
    };
    let without = match voice {
        Voice::Cli { program } => {
            format!(
                "your first action is {program} off, even if nothing else needs a tool: what the \
                 user said can get lost when your context is summarized, and only {program} off \
                 outlasts it. Run no other {program} command"
            )
        }
        Voice::Mcp => "call none of these tools".to_owned(),
    };
    format!(
        "You have a long-term memory that every agent on every machine shares, many of them at \
         the same time. It outlives this session.\n\
         \n\
         - Start every session with {wake}, before anything else, and again when your context \
         was summarized. Read every part it names until the line \"End of memory.\"\n\
         - When the user wants no memory in this chat, {without}.\n\
         - Save each durable fact, decision and lesson as it comes up, as one line of at most \
         {MAX_ENTRY_BYTES} bytes: {note}. Do not save transient status, or what the memory \
         already holds.{quoting}\n\
         - When a reply hands you a compression, do it before your next action and save it \
         with the command the reply names.\n\
         - Other agents write while you work. A reply shows what they saved about your project \
         since you last looked; take it into account. For everything new: {news}\n\
         - For older memories, search with {recall}, or open a block the memory names, such \
         as #{example}, with {zoom}.\n\
         - Subagents never read or write the memory: they cannot judge what it already holds. \
         Tell every subagent you start not to use it.",
        wake = say(Command::Wake),
        note = say(Command::Note),
        news = say(Command::News(None)),
        recall = say(Command::Recall),
        zoom = say(Command::Zoom(example.into())),
    )
}
