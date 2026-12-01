use std::io::Read;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use mnemosyne::auth::{self, Access, Gate, Password, Tokens, Whois};
use mnemosyne::server;
use mnemosyne::service::Service;

/// Serve one memory to every agent on every machine.
#[derive(Parser)]
#[command(
    version,
    args_conflicts_with_subcommands = true,
    subcommand_negates_reqs = true
)]
struct Args {
    #[command(subcommand)]
    command: Option<Command>,

    /// Address and port to listen on; repeat it, or separate addresses with commas in the
    /// variable, to listen on several. Plain HTTP; put a proxy that terminates TLS in front of
    /// it to reach it beyond a trusted network.
    #[arg(
        long,
        env = "MNEMOSYNE_LISTEN",
        default_value = "127.0.0.1:45732",
        value_delimiter = ','
    )]
    listen: Vec<SocketAddr>,

    /// The SQLite database holding every bank, created when missing.
    #[arg(long, env = "MNEMOSYNE_DATABASE", required = true)]
    database: Option<PathBuf>,

    /// How long a compression handed to one agent is kept from the others.
    #[arg(long, env = "MNEMOSYNE_LEASE_SECONDS", default_value_t = 120)]
    lease_seconds: u64,

    /// Who may read and write.
    #[arg(long, env = "MNEMOSYNE_ACCESS", value_enum, default_value_t = Access::Password)]
    access: Access,

    /// The tokens agents may send, one `name sha256hex` line each; `mnemosyned token <name>`
    /// makes one.
    #[arg(long, env = "MNEMOSYNE_TOKENS_FILE")]
    tokens_file: Option<PathBuf>,

    /// The password people sign in with at /auth/login, as the argon2id PHC string
    /// `mnemosyned password-hash` writes.
    #[arg(long, env = "MNEMOSYNE_PASSWORD_HASH_FILE")]
    password_hash_file: Option<PathBuf>,

    /// The app capability the tailnet policy must grant a node toward this one, such as
    /// example.com/cap/mnemosyne. Without it, every tailnet node is let in.
    #[arg(long, env = "MNEMOSYNE_TAILNET_CAPABILITY")]
    tailnet_capability: Option<String>,

    /// tailscaled's LocalAPI socket, asked who a tailnet peer is.
    #[arg(long, env = "MNEMOSYNE_TAILSCALE_SOCKET", default_value = auth::SOCKET)]
    tailscale_socket: PathBuf,
}

#[derive(Subcommand)]
enum Command {
    /// Print a new token and the line that lets it in, to add to the tokens file.
    Token {
        /// What the server records as the source of what the token writes.
        name: String,
    },
    /// Read a password on stdin and print its argon2id hash, for --password-hash-file.
    PasswordHash,
}

fn main() -> ExitCode {
    let args = Args::parse();
    let done = match args.command {
        Some(Command::Token { ref name }) => token(name),
        Some(Command::PasswordHash) => password_hash(),
        None => serve(args),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("mnemosyned: {error}");
            ExitCode::FAILURE
        }
    }
}

fn token(name: &str) -> Result<(), String> {
    let (token, line) = auth::mint(name)?;
    println!("The token, for MNEMOSYNE_TOKEN or a token file on the agent's machine:");
    println!("{token}");
    println!("The line that lets it in, for the server's tokens file:");
    println!("{line}");
    Ok(())
}

fn password_hash() -> Result<(), String> {
    let mut password = String::new();
    std::io::stdin()
        .read_to_string(&mut password)
        .map_err(|error| format!("cannot read the password: {error}"))?;
    let password = password.strip_suffix('\n').unwrap_or(&password);
    let password = password.strip_suffix('\r').unwrap_or(password);
    if password.is_empty() {
        return Err("no password on stdin".to_owned());
    }
    println!("{}", auth::hash(password)?);
    Ok(())
}

fn read(path: &Path) -> Result<String, String> {
    std::fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
}

fn gate(args: &Args) -> Result<Gate, String> {
    let at = |path: &Path, error: String| format!("{}: {error}", path.display());
    let tokens = match &args.tokens_file {
        Some(path) => Tokens::parse(&read(path)?).map_err(|error| at(path, error))?,
        None => Tokens::default(),
    };
    let password = match &args.password_hash_file {
        Some(path) => Some(Password::parse(&read(path)?).map_err(|error| at(path, error))?),
        None => None,
    };
    let no_credentials = args.tokens_file.is_none() && args.password_hash_file.is_none();
    if args.access.rule().credentials && no_credentials {
        return Err(
            "this access mode lets callers in by token or password, and none is set: pass \
             --tokens-file, --password-hash-file or both"
                .to_owned(),
        );
    }
    let whois = Whois {
        socket: args.tailscale_socket.clone(),
        capability: args.tailnet_capability.clone(),
    };
    Ok(Gate::new(args.access, tokens, password, whois))
}

#[tokio::main]
async fn serve(args: Args) -> Result<(), String> {
    let gate = Arc::new(gate(&args)?);
    let database = args.database.expect("clap requires --database to serve");
    let lease = Duration::from_secs(args.lease_seconds);
    let service = Service::open(&database, lease)
        .map_err(|error| format!("{}: {error}", database.display()))?;
    let mut listeners = Vec::new();
    for address in &args.listen {
        let listener = tokio::net::TcpListener::bind(address)
            .await
            .map_err(|error| format!("cannot listen on {address}: {error}"))?;
        listeners.push(listener);
    }
    let on: Vec<String> = args.listen.iter().map(|a| format!("http://{a}")).collect();
    eprintln!(
        "mnemosyned: serving {} on {}, access {}",
        database.display(),
        on.join(" and "),
        args.access
            .to_possible_value()
            .expect("every mode has a name")
            .get_name()
    );
    server::serve(listeners, Arc::new(service), gate, stopped())
        .await
        .map_err(|error| error.to_string())
}

async fn stopped() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("a SIGTERM handler");
    tokio::select! {
        _ = term.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
    eprintln!("mnemosyned: stopping");
}
