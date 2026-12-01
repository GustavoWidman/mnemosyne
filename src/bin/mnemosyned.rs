//! The memory server: one SQLite database, served over HTTP.

use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use mnemosyne::server;
use mnemosyne::service::Service;

/// Serve one memory to every agent on every machine.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// Address and port to listen on. Plain HTTP; put a proxy that terminates TLS in front of
    /// it to reach it beyond a trusted network.
    #[arg(long, env = "MNEMOSYNE_LISTEN", default_value = "127.0.0.1:45732")]
    listen: SocketAddr,

    /// The SQLite database holding every bank, created when missing.
    #[arg(long, env = "MNEMOSYNE_DATABASE")]
    database: PathBuf,

    /// How long a compression handed to one agent is kept from the others.
    #[arg(long, env = "MNEMOSYNE_LEASE_SECONDS", default_value_t = 120)]
    lease_seconds: u64,
}

#[tokio::main]
async fn main() -> ExitCode {
    let args = Args::parse();
    let lease = Duration::from_secs(args.lease_seconds);
    let service = match Service::open(&args.database, lease) {
        Ok(service) => Arc::new(service),
        Err(error) => {
            eprintln!("mnemosyned: {}: {error}", args.database.display());
            return ExitCode::FAILURE;
        }
    };
    let listener = match tokio::net::TcpListener::bind(args.listen).await {
        Ok(listener) => listener,
        Err(error) => {
            eprintln!("mnemosyned: cannot listen on {}: {error}", args.listen);
            return ExitCode::FAILURE;
        }
    };
    eprintln!(
        "mnemosyned: serving {} on http://{}",
        args.database.display(),
        args.listen
    );
    match server::serve(listener, service, stopped()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("mnemosyned: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Resolves on SIGTERM or SIGINT.
async fn stopped() {
    use tokio::signal::unix::{SignalKind, signal};
    let mut term = signal(SignalKind::terminate()).expect("a SIGTERM handler");
    tokio::select! {
        _ = term.recv() => {}
        _ = tokio::signal::ctrl_c() => {}
    }
    eprintln!("mnemosyned: stopping");
}
