//! The command agents run to read and write the memory a `mnemosyned` serves.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand};
use mnemosyne::api::BankName;
use mnemosyne::client::{Answer, Client, Unreachable};
use mnemosyne::core::plural;
use mnemosyne::optmem;
use serde::Deserialize;
use uuid::Uuid;

const DEFAULT_URL: &str = "http://127.0.0.1:45732";
const DEFAULT_BANK: &str = "default";

/// One memory for every agent on every machine.
///
/// The server is MNEMOSYNE_URL (default http://127.0.0.1:45732) and the memory is
/// MNEMOSYNE_BANK (default `default`). Either can also be set as `url` or `bank` in
/// ~/.config/mnemosyne/config.toml; the environment wins.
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
        /// The memory count the document was written at, as the previous part names it.
        t: Option<u64>,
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
    /// Load an OptMem memory directory into this memory, which must be empty.
    Import { dir: PathBuf },
    /// Write this memory as an OptMem memory directory, which must be new or empty.
    Export { dir: PathBuf },
}

/// The settings `config.toml` may hold.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    url: Option<String>,
    bank: Option<String>,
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

/// Runs one command. `Ok(None)` means it printed its own reply.
fn run(command: Command) -> Result<Option<Answer>, String> {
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
    let source = gethostname::gethostname().to_string_lossy().into_owned();
    let client = Client::new(&url, &bank, &program(), &source);
    let unreachable =
        |Unreachable(error)| format!("cannot reach the memory server at {url}: {error}");

    let answer = match command {
        Command::Init => client.init(),
        Command::Wake { part, t } => client.wake(part, t),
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

/// What this process was invoked as, so the commands replies name run as typed. A name a
/// shell would split falls back to `mnem`.
fn program() -> String {
    std::env::args()
        .next()
        .filter(|name| !name.is_empty() && name.chars().all(|c| c.is_ascii_graphic()))
        .unwrap_or_else(|| "mnem".to_owned())
}

/// `config.toml` under `$XDG_CONFIG_HOME/mnemosyne`, else `~/.config/mnemosyne`.
fn file() -> Result<File, String> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config")));
    let Some(path) = base.map(|base| base.join("mnemosyne").join("config.toml")) else {
        return Ok(File::default());
    };
    match std::fs::read_to_string(&path) {
        Ok(text) => toml::from_str(&text).map_err(|error| format!("{}: {error}", path.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(File::default()),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}
