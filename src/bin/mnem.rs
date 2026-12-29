use std::io::{ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use clap::{Args, Parser, Subcommand};
use mnemosyne::api::{BankName, Note, Search, WakeQuery};
use mnemosyne::client::{Answer, Client, Unreachable};
use mnemosyne::core::{self, Entry, MAX_ENTRY_BYTES, Voice, plural};
use mnemosyne::identity::Identity;
use mnemosyne::local::{Local, Switch};
use mnemosyne::optmem;
use serde::Deserialize;
use uuid::Uuid;

const DEFAULT_URL: &str = "http://127.0.0.1:45732";
const DEFAULT_BANK: &str = "default";

/// One memory for every agent on every machine.
///
/// The server is MNEMOSYNE_URL (default http://127.0.0.1:45732) and the memory is
/// MNEMOSYNE_BANK (default `default`). Either can also be set as `url` or `bank` in
/// ~/.config/mnemosyne/config.toml; the environment wins. A server that asks for a token gets
/// MNEMOSYNE_TOKEN, or the contents of MNEMOSYNE_TOKEN_FILE or of the file's `token_file`.
#[derive(Parser)]
#[command(name = "mnem", version, arg_required_else_help = true)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create the memory. Every other command refuses a memory that does not exist.
    Init,
    /// Read the memory. Run it first, every session, and follow it to the end.
    #[command(alias = "read")]
    Wake {
        /// The part to read, from 1.
        part: Option<usize>,
        /// The document's mark, as the previous part names it.
        mark: Option<u64>,
        /// Print every part in one output.
        #[arg(long, conflicts_with_all = ["part", "mark"])]
        all: bool,
        /// Print a coarser memory that takes about this many bytes, for a startup hook with a
        /// limit on its output.
        #[arg(long, value_name = "BYTES", conflicts_with_all = ["part", "mark", "all"])]
        fit: Option<usize>,
    },
    /// Save one memory, or several: each argument is one short line.
    #[command(visible_aliases = ["add", "save"])]
    Note {
        /// One line each. `-` reads lines from stdin instead, where the shell leaves quotes,
        /// `$` and backticks alone.
        #[arg(required = true, allow_hyphen_values = true)]
        lines: Vec<String>,
    },
    /// Read what other agents saved since this session last read the memory.
    News {
        /// Start from this memory instead.
        #[arg(value_parser = id)]
        since: Option<u64>,
    },
    /// Search every memory: all the words, in any order, each a case-insensitive regex.
    #[command(visible_aliases = ["search", "grep"])]
    Recall(Recall),
    /// Open a block of the tree, any run of memories, or the memories around one.
    #[command(alias = "open")]
    Zoom {
        /// Like 1024-2047, 2330-2341 or 2341.
        range: String,
    },
    /// Get the next compression, or save one: nap <block> "<summary>".
    Nap {
        #[arg(requires = "text")]
        block: Option<String>,
        /// One line. `-` reads it from stdin instead, where the shell leaves quotes, `$` and
        /// backticks alone.
        #[arg(allow_hyphen_values = true)]
        text: Option<String>,
    },
    /// Drop a bad summary, and what was built on it; nap writes them again.
    Forget { block: String },
    /// Show the memory's knobs, or set some: config NAME=VALUE ...
    Config { settings: Vec<String> },
    /// Show the server, the memory, who this is to them and who else is at work.
    Status,
    /// Turn the memory off in this chat, until `on`.
    Off,
    /// Turn it back on in this chat.
    On,
    /// Print how an agent uses the memory, for its CLAUDE.md or AGENTS.md.
    Instructions,
    /// Load a memory into this one, which must be empty: a file `export` wrote, or an OptMem
    /// directory.
    Import { from: PathBuf },
    /// Write this whole memory to a file, or to stdout.
    Export {
        to: Option<PathBuf>,
        /// Write an OptMem directory instead, which must be new or empty.
        #[arg(long, value_name = "DIR", conflicts_with = "to")]
        optmem: Option<PathBuf>,
    },
}

#[derive(Args)]
struct Recall {
    words: Vec<String>,
    /// The first memory or day to search, like 2341 or 2026-12-01.
    #[arg(long)]
    since: Option<String>,
    /// The last memory or day to search.
    #[arg(long)]
    until: Option<String>,
    /// Only what this machine or agent wrote; part of its name is enough.
    #[arg(long)]
    by: Option<String>,
    /// Only what was written in this project; part of its name is enough.
    #[arg(long = "in", value_name = "PROJECT")]
    project: Option<String>,
    /// How many memories to print, at most.
    #[arg(short = 'n', long)]
    limit: Option<usize>,
    /// What grep would need for the search this already is.
    #[arg(short = 'i', short_aliases = ['E', 'r', 'P'], hide = true, action = clap::ArgAction::Count)]
    _grep: u8,
}

fn id(text: &str) -> Result<u64, std::num::ParseIntError> {
    text.strip_prefix('#').unwrap_or(text).parse()
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    url: Option<String>,
    bank: Option<String>,
    token_file: Option<PathBuf>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    match run(cli.command) {
        Ok(Answer { ok: true, body, .. }) => {
            // a reader that closed the pipe has what it wanted
            let _ = writeln!(std::io::stdout(), "{body}");
            ExitCode::SUCCESS
        }
        Ok(Answer { body, .. }) => {
            eprintln!("{body}");
            ExitCode::FAILURE
        }
        Err(message) => {
            eprintln!("mnem: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> Result<Answer, String> {
    if let Command::Instructions = command {
        let voice = Voice::Cli { program: program() };
        return Ok(said(core::instructions(&voice)));
    }
    let identity = Identity::find(variable, std::env::current_dir().ok().as_deref());
    let state = base("XDG_STATE_HOME", ".local/state");
    if let Some(answer) = switch(&command, state.as_deref(), &identity.session)? {
        return Ok(answer);
    }
    let file = file()?;
    let setting = |name: &str, from_file: Option<String>, default: &str| {
        variable(name)
            .or(from_file)
            .unwrap_or_else(|| default.to_owned())
    };
    let url = setting("MNEMOSYNE_URL", file.url, DEFAULT_URL);
    let bank: BankName = setting("MNEMOSYNE_BANK", file.bank, DEFAULT_BANK)
        .parse()
        .map_err(|error| format!("MNEMOSYNE_BANK: {error}"))?;
    let token = token(file.token_file)?;
    let mnem = Mnem {
        client: Client::new(&url, &bank, &program(), token.as_deref(), &identity),
        local: state.map(|state| Local::new(state, &url, &bank)),
        url,
    };
    mnem.run(command)
}

/// Answers `off` and `on`, and refuses every other command while the chat has the memory off.
/// `None` lets the command run. This has to come before the client speaks to a server.
fn switch(
    command: &Command,
    state: Option<&Path>,
    session: &str,
) -> Result<Option<Answer>, String> {
    let turns = matches!(command, Command::Off | Command::On);
    let chat = match state {
        _ if session.is_empty() => Err("This chat has no id to keep that under. Set \
             MNEMOSYNE_SESSION to a name for the chat, and keep it set for every command."),
        None => Err("There is nowhere to keep that. Set HOME or XDG_STATE_HOME."),
        Some(state) => Ok(Switch::new(state, session)),
    };
    let chat = match chat {
        Ok(chat) => chat,
        Err(why) if turns => return Err(why.to_owned()),
        Err(_) => return Ok(None),
    };
    let program = program();
    let failed = |error| format!("The memory could not be turned on or off: {error}.");
    match command {
        Command::Off => {
            chat.off().map_err(failed)?;
            Ok(Some(said(format!(
                "Memory is off in this chat, and stays off when your context is summarized. Do \
                 not use what you have read of it, and run no other {program} command."
            ))))
        }
        Command::On => {
            chat.on().map_err(failed)?;
            Ok(Some(said(format!(
                "Memory is on in this chat. Read it: {program} wake"
            ))))
        }
        _ if chat.is_off() => Err(format!(
            "Memory is off in this chat, because the user turned it off. Nothing was read or \
             saved. Carry on without it, and run {program} on only if the user asks for the \
             memory back."
        )),
        _ => Ok(None),
    }
}

struct Mnem {
    client: Client,
    /// Where this machine keeps what the server could not take or give. Without a home, nowhere.
    local: Option<Local>,
    url: String,
}

impl Mnem {
    fn run(&self, command: Command) -> Result<Answer, String> {
        let reachable = self.deliver();
        let client = &self.client;
        let answer = match command {
            Command::Wake {
                part,
                mark,
                all,
                fit,
            } => {
                let query = WakeQuery {
                    part,
                    mark,
                    all,
                    fit,
                };
                return self.wake(&query, reachable);
            }
            Command::Note { lines } => return self.note(lines, reachable),
            _ if reachable.is_err() => reachable.map(|()| unreachable!("the server is away")),
            Command::Init => client.init(),
            Command::News { since } => client.news(since),
            Command::Nap { block: None, .. } => client.next_nap(),
            Command::Nap {
                block: Some(block),
                text,
            } => {
                let text = match text {
                    Some(dash) if dash == "-" => stdin()?,
                    text => text.unwrap_or_default(),
                };
                client.nap(&block, &text)
            }
            Command::Recall(recall) => client.recall(&Search {
                terms: recall.words,
                since: recall.since,
                until: recall.until,
                by: recall.by,
                project: recall.project,
                limit: recall.limit,
            }),
            Command::Zoom { range } => client.zoom(&range),
            Command::Forget { block } => client.forget(&block),
            Command::Config { settings } => client.config(&settings),
            Command::Status => {
                let asked = Instant::now();
                client.status().map(|mut answer| {
                    let took = asked.elapsed().as_millis();
                    answer.body = format!("{} answered in {took} ms.\n{}", self.url, answer.body);
                    answer
                })
            }
            Command::Import { from } => client.import(&optmem::load(&from)?),
            Command::Export { to, optmem } => {
                return self.export(to.as_deref(), optmem.as_deref());
            }
            Command::Off | Command::On | Command::Instructions => {
                unreachable!("answered with no server")
            }
        };
        answer.map_err(|error| self.away(&error))
    }

    /// Reads the memory, or prints the last one read here when the server is away.
    fn wake(
        &self,
        query: &WakeQuery,
        reachable: Result<(), Unreachable>,
    ) -> Result<Answer, String> {
        let what = match query {
            WakeQuery { all: true, .. } => "all".to_owned(),
            WakeQuery { fit: Some(fit), .. } => format!("fit-{fit}"),
            WakeQuery { part, .. } => format!("part-{}", part.unwrap_or(1)),
        };
        match reachable.and_then(|()| self.client.wake(query)) {
            Ok(answer) => {
                if let (true, Some(local)) = (answer.ok, &self.local) {
                    let _ = local.keep_wake(&what, &answer.body);
                }
                Ok(answer)
            }
            Err(error) => {
                let kept = self.local.as_ref().and_then(|local| local.wake(&what));
                let (at, body) = kept.ok_or_else(|| self.away(&error))?;
                let hours = at.elapsed().map_or(0, |since| since.as_secs() / 3600);
                let age = match hours {
                    0 => "less than an hour ago".to_owned(),
                    hours => format!("{} ago", plural(hours, "hour", "hours")),
                };
                Ok(said(format!(
                    "{}\nThis is the memory as this machine last read it, {age}. Notes you save \
                     are kept here and delivered later.\n\n{body}",
                    self.away(&error)
                )))
            }
        }
    }

    /// Saves each line, or keeps them here until the server is back.
    fn note(
        &self,
        lines: Vec<String>,
        reachable: Result<(), Unreachable>,
    ) -> Result<Answer, String> {
        let texts = match lines.as_slice() {
            [dash] if dash == "-" => {
                let input = stdin()?;
                let lines = input.lines().filter(|line| !line.trim().is_empty());
                lines.map(str::to_owned).collect()
            }
            _ => lines,
        };
        let mut note = Note {
            texts,
            request: Uuid::now_v7(),
            at: None,
        };
        let error = match reachable.and_then(|()| self.client.note(&note)) {
            Ok(answer) => return Ok(answer),
            Err(error) => error,
        };
        for text in &note.texts {
            Entry::new(text, MAX_ENTRY_BYTES).map_err(|error| error.to_string())?;
        }
        let since = SystemTime::now().duration_since(UNIX_EPOCH);
        note.at = since.ok().map(|since| since.as_millis() as i64);
        let away = self.away(&error);
        let local = self.local.as_ref().ok_or(&away)?;
        local
            .keep_note(&note)
            .map_err(|error| format!("{away} The note could not be kept here either: {error}."))?;
        Ok(said(format!(
            "{away}\nThe note is kept on this machine, and the next mnem command that reaches \
             the server delivers it. Do not save it again."
        )))
    }

    /// Delivers the notes kept while the server was away. Fails when it still is.
    fn deliver(&self) -> Result<(), Unreachable> {
        let Some(local) = &self.local else {
            return Ok(());
        };
        let mut delivered = 0;
        for note in local.undelivered() {
            let answer = self.client.note(&note)?;
            local.delivered(&note);
            if answer.ok {
                delivered += note.texts.len() as u64;
            } else {
                let texts = note.texts.join("\n");
                eprintln!("A note kept while the server was away was refused.\n{texts}");
                eprintln!("{}\n", answer.body);
            }
        }
        if delivered > 0 {
            let notes = plural(delivered, "note", "notes");
            eprintln!("Delivered {notes} kept while the server was away.\n");
        }
        Ok(())
    }

    fn export(&self, to: Option<&Path>, optmem: Option<&Path>) -> Result<Answer, String> {
        let rows = match self.client.export().map_err(|error| self.away(&error))? {
            Ok(rows) => rows,
            Err(refusal) => return Ok(refusal),
        };
        let place = match (to, optmem) {
            (_, Some(dir)) => {
                optmem::write(dir, &rows)?;
                dir
            }
            (None, None) => {
                return serde_json::to_string(&rows)
                    .map(said)
                    .map_err(|error| error.to_string());
            }
            (Some(file), None) => {
                let json = serde_json::to_vec(&rows).map_err(|error| error.to_string())?;
                std::fs::write(file, json)
                    .map_err(|error| format!("{}: {error}", file.display()))?;
                file
            }
        };
        Ok(said(format!(
            "Exported {} and {} to {}.",
            plural(rows.memories.len() as u64, "memory", "memories"),
            plural(rows.summaries.len() as u64, "summary", "summaries"),
            place.display()
        )))
    }

    fn away(&self, Unreachable(error): &Unreachable) -> String {
        format!(
            "The memory server at {} does not answer: {error}.",
            self.url
        )
    }
}

fn said(body: String) -> Answer {
    Answer {
        ok: true,
        status: 200,
        body,
    }
}

/// Everything stdin holds, for a text given as `-`.
fn stdin() -> Result<String, String> {
    let mut input = String::new();
    std::io::stdin()
        .read_to_string(&mut input)
        .map_err(|error| format!("cannot read stdin: {error}"))?;
    Ok(input)
}

fn program() -> String {
    std::env::args()
        .next()
        .filter(|name| !name.is_empty() && name.chars().all(|c| c.is_ascii_graphic()))
        .unwrap_or_else(|| "mnem".to_owned())
}

fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|value| !value.is_empty())
}

/// The directory `variable` names, or `fallback` in the user's home.
fn base(name: &str, fallback: &str) -> Option<PathBuf> {
    let named = variable(name).map(PathBuf::from);
    named.or_else(|| variable("HOME").map(|home| Path::new(&home).join(fallback)))
}

/// MNEMOSYNE_TOKEN, else the file MNEMOSYNE_TOKEN_FILE names, else the one `token_file` names.
fn token(from_file: Option<PathBuf>) -> Result<Option<String>, String> {
    if let Some(token) = variable("MNEMOSYNE_TOKEN") {
        return Ok(Some(token.trim().to_owned()));
    }
    let named = variable("MNEMOSYNE_TOKEN_FILE").map(PathBuf::from);
    let Some(path) = named.or(from_file) else {
        return Ok(None);
    };
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    match text.trim() {
        "" => Err(format!("{} holds no token", path.display())),
        token => Ok(Some(token.to_owned())),
    }
}

fn file() -> Result<File, String> {
    let Some(base) = base("XDG_CONFIG_HOME", ".config") else {
        return Ok(File::default());
    };
    let path = base.join("mnemosyne").join("config.toml");
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let mut file: File =
                toml::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
            let dir = path.parent().unwrap_or(Path::new("."));
            file.token_file = file.token_file.map(|token| dir.join(token));
            Ok(file)
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(File::default()),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}
