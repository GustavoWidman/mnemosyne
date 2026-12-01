use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use mnemosyne::api::BankName;
use mnemosyne::client::{Answer, Client, Unreachable};
use mnemosyne::core::{self, Voice, plural};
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
#[command(name = "mnem", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Create the memory. Every other command refuses a memory that does not exist.
    Init,
    /// Read the memory. Run it first, every session, and follow it to the end.
    Wake {
        /// The part to read, from 1.
        part: Option<usize>,
        /// The document's mark, as the previous part names it.
        mark: Option<u64>,
        /// Print every part in one output, for a hook that hands it to an agent at startup.
        #[arg(long, conflicts_with_all = ["part", "mark"])]
        all: bool,
    },
    /// Save one memory: one short line.
    Note {
        #[arg(allow_hyphen_values = true)]
        text: String,
    },
    /// Get the next compression, or save one: nap <block> "<summary>".
    Nap {
        #[arg(requires = "text")]
        block: Option<String>,
        #[arg(allow_hyphen_values = true)]
        text: Option<String>,
    },
    /// Search every memory with a case-insensitive regex.
    Recall {
        #[arg(allow_hyphen_values = true)]
        pattern: String,
    },
    /// Open a block of the tree into its two halves.
    Zoom { block: String },
    /// Drop a bad summary, and what was built on it; nap writes them again.
    Forget { block: String },
    /// Show the memory's knobs, or set some: config NAME=VALUE ...
    Config { settings: Vec<String> },
    /// Print how an agent uses the memory, for its CLAUDE.md or AGENTS.md.
    Instructions,
    /// Load an OptMem memory directory into this memory, which must be empty.
    Import { dir: PathBuf },
    /// Write this memory as an OptMem memory directory, which must be new or empty.
    Export { dir: PathBuf },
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
        Ok(Some(answer)) if answer.ok => {
            println!("{}", answer.body);
            ExitCode::SUCCESS
        }
        Ok(Some(answer)) => {
            eprintln!("{}", answer.body);
            ExitCode::FAILURE
        }
        Ok(None) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("mnem: {message}");
            ExitCode::FAILURE
        }
    }
}

fn run(command: Command) -> Result<Option<Answer>, String> {
    if let Command::Instructions = command {
        let voice = Voice::Cli { program: program() };
        println!("{}", core::instructions(&voice));
        return Ok(None);
    }
    let file = file()?;
    let setting = |name: &str, from_file: Option<String>, default: &str| {
        std::env::var(name)
            .ok()
            .filter(|value| !value.is_empty())
            .or(from_file)
            .unwrap_or_else(|| default.to_owned())
    };
    let url = setting("MNEMOSYNE_URL", file.url, DEFAULT_URL);
    let bank: BankName = setting("MNEMOSYNE_BANK", file.bank, DEFAULT_BANK)
        .parse()
        .map_err(|error| format!("MNEMOSYNE_BANK: {error}"))?;
    let token = token(file.token_file)?;
    let client = Client::new(&url, &bank, &program(), token.as_deref());
    let unreachable =
        |Unreachable(error)| format!("cannot reach the memory server at {url}: {error}");

    let answer = match command {
        Command::Init => client.init(),
        Command::Wake { all: true, .. } => client.wake_all(),
        Command::Wake { part, mark, .. } => client.wake(part, mark),
        Command::Note { text } => {
            let today = chrono::Local::now().date_naive().to_string();
            client.note(&text, &today, Uuid::now_v7())
        }
        Command::Nap { block: None, .. } => client.next_nap(),
        Command::Nap {
            block: Some(block),
            text,
        } => client.nap(&block, &text.unwrap_or_default()),
        Command::Recall { pattern } => client.recall(&pattern),
        Command::Zoom { block } => client.zoom(&block),
        Command::Forget { block } => client.forget(&block),
        Command::Config { settings } => client.config(&settings),
        Command::Instructions => unreachable!("instructions need no server"),
        Command::Import { dir } => client.import(&optmem::read(&dir)?),
        Command::Export { dir } => return export(&client, &dir).map_err(unreachable)?,
    };
    answer.map(Some).map_err(unreachable)
}

fn export(client: &Client, dir: &Path) -> Result<Result<Option<Answer>, String>, Unreachable> {
    let dump = match client.export()? {
        Ok(dump) => dump,
        Err(refusal) => return Ok(Ok(Some(refusal))),
    };
    Ok(optmem::write(dir, &dump).map(|()| {
        println!(
            "Exported {} and {} to {}.",
            plural(dump.memories.len() as u64, "memory", "memories"),
            plural(dump.summaries.len() as u64, "summary", "summaries"),
            dir.display()
        );
        None
    }))
}

fn program() -> String {
    std::env::args()
        .next()
        .filter(|name| !name.is_empty() && name.chars().all(|c| c.is_ascii_graphic()))
        .unwrap_or_else(|| "mnem".to_owned())
}

/// MNEMOSYNE_TOKEN, else the file MNEMOSYNE_TOKEN_FILE names, else the one `token_file` names.
fn token(from_file: Option<PathBuf>) -> Result<Option<String>, String> {
    let set = |name: &str| std::env::var_os(name).filter(|value| !value.is_empty());
    if let Some(token) = set("MNEMOSYNE_TOKEN") {
        let token = token
            .into_string()
            .map_err(|_| "MNEMOSYNE_TOKEN is not UTF-8")?;
        return Ok(Some(token.trim().to_owned()));
    }
    let Some(path) = set("MNEMOSYNE_TOKEN_FILE").map(PathBuf::from).or(from_file) else {
        return Ok(None);
    };
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    match text.trim() {
        "" => Err(format!("{} holds no token", path.display())),
        token => Ok(Some(token.to_owned())),
    }
}

fn file() -> Result<File, String> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));
    let Some(path) = base.map(|base| base.join("mnemosyne").join("config.toml")) else {
        return Ok(File::default());
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => {
            let mut file: File =
                toml::from_str(&text).map_err(|error| format!("{}: {error}", path.display()))?;
            let dir = path.parent().unwrap_or(Path::new("."));
            file.token_file = file.token_file.map(|token| dir.join(token));
            Ok(file)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(File::default()),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}
