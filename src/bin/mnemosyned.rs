use std::io::Read;
use std::net::{IpAddr, SocketAddr};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use mnemosyne::auth::doors::{Addresses, Doors};
use mnemosyne::auth::passes::Passes;
use mnemosyne::auth::{self, Access, Gate, Names, Password, Tokens, Whois};
use mnemosyne::clock;
use mnemosyne::server::{self, Certificate};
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
    /// variable, to listen on several. Each speaks plain HTTP, and with --certificate TLS on
    /// the same port.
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

    /// The TLS certificate and its chain, as a PEM file. It is read again when it changes.
    #[arg(long, env = "MNEMOSYNE_CERTIFICATE", requires = "certificate_key")]
    certificate: Option<PathBuf>,

    /// The certificate's private key, as a PEM file.
    #[arg(long, env = "MNEMOSYNE_CERTIFICATE_KEY", requires = "certificate")]
    certificate_key: Option<PathBuf>,

    /// Another name tailnet nodes may reach the server by, such as memory.example.com. Its
    /// addresses need no mention, and over https neither do names under ts.net and those in the
    /// addresses below. A name given here counts over plain http too.
    #[arg(long = "name", env = "MNEMOSYNE_NAMES", value_delimiter = ',')]
    names: Vec<String>,

    /// A reverse proxy to believe about who calls, by its address, such as 127.0.0.1. Whoever it
    /// puts last in X-Forwarded-For is the caller, and is on the tailnet if that address is.
    #[arg(long = "proxy", env = "MNEMOSYNE_PROXIES", value_delimiter = ',')]
    proxies: Vec<IpAddr>,

    /// The dashboard's public address, such as https://memory.example.com. Browsers and apps can
    /// then get in from off the tailnet, each once a tailnet node lets it.
    #[arg(long, env = "MNEMOSYNE_PUBLIC_URL", requires = "tailnet_url")]
    public_url: Option<String>,

    /// The public address apps use for MCP, if it is not --public-url.
    #[arg(long, env = "MNEMOSYNE_MCP_URL", requires = "public_url")]
    mcp_url: Option<String>,

    /// The address tailnet nodes let others in at, such as https://oracle.tail1234.ts.net:45732.
    #[arg(long, env = "MNEMOSYNE_TAILNET_URL", requires = "public_url")]
    tailnet_url: Option<String>,

    /// The SQLite database of who was let in, created when missing. Without it, that is the
    /// memory's own path with .passes added.
    #[arg(long, env = "MNEMOSYNE_PASSES", requires = "public_url")]
    passes: Option<PathBuf>,

    /// The built dashboard to serve at /. Without it, the server has none.
    #[arg(long, env = "MNEMOSYNE_WEB")]
    web: Option<PathBuf>,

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
    let doors = doors(args)?;
    let public = doors.iter().flat_map(|doors| doors.addresses.names());
    let names = Names::new(args.names.clone(), public.collect());
    let gate = Gate::new(args.access, tokens, password, whois, names).behind(args.proxies.clone());
    Ok(match doors {
        Some(doors) => gate.with_doors(doors),
        None => gate,
    })
}

fn doors(args: &Args) -> Result<Option<Doors>, String> {
    let (Some(site), Some(tailnet)) = (&args.public_url, &args.tailnet_url) else {
        return Ok(None);
    };
    if !args.access.rule().tailnet {
        return Err(
            "--public-url lets others in by the word of a tailnet node, and this access mode \
             knows none: use --access tailnet or tailnet-or-password"
                .to_owned(),
        );
    }
    let addresses = Addresses::new(site, args.mcp_url.as_deref(), tailnet)?;
    let path = args.passes.clone().unwrap_or_else(|| {
        let mut path = args.database.clone().unwrap_or_default().into_os_string();
        path.push(".passes");
        path.into()
    });
    let passes = Passes::open(&path).map_err(|error| format!("{}: {error}", path.display()))?;
    Ok(Some(Doors::new(addresses, passes)))
}

#[tokio::main]
async fn serve(args: Args) -> Result<(), String> {
    clock::check()?;
    let gate = Arc::new(gate(&args)?);
    let certificate = match (&args.certificate, &args.certificate_key) {
        (Some(cert), Some(key)) => Some(Certificate::load(cert, key)?),
        _ => None,
    };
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
    let on: Vec<String> = args.listen.iter().map(SocketAddr::to_string).collect();
    eprintln!(
        "mnemosyned: serving {} on {}{}, access {}",
        database.display(),
        on.join(" and "),
        certificate.as_ref().map_or("", |_| " with tls"),
        args.access
            .to_possible_value()
            .expect("every mode has a name")
            .get_name()
    );
    let web = args.web.as_deref();
    if let Some(dir) = web.filter(|dir| !dir.join("index.html").is_file()) {
        return Err(format!("{} holds no index.html", dir.display()));
    }
    server::serve(
        listeners,
        certificate,
        Arc::new(service),
        gate,
        web,
        stopped(),
    )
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
