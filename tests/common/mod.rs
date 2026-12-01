#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use mnemosyne::auth::{self, Access, Gate, Password, Tokens, Whois};
use mnemosyne::client::{Answer, Client};
use mnemosyne::server;
use mnemosyne::service::Service;
use tempfile::TempDir;
use tokio::sync::oneshot;

/// The name the server records for what [`Server::client`] writes.
pub const AGENT: &str = "tester";

pub struct Server {
    pub url: String,
    /// A token the server lets in as [`AGENT`].
    pub token: String,
    pub database: PathBuf,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
    _dir: TempDir,
}

impl Server {
    /// A server in password mode that knows one token.
    pub fn start(lease: Duration) -> Self {
        Self::with(lease, Access::Password, None)
    }

    pub fn with(lease: Duration, access: Access, password: Option<Password>) -> Self {
        let (token, line) = auth::mint(AGENT).unwrap();
        let whois = Whois {
            socket: "/nonexistent/tailscaled.sock".into(),
            capability: None,
        };
        let gate = Arc::new(Gate::new(
            access,
            Tokens::parse(&line).unwrap(),
            password,
            whois,
        ));
        let dir = tempfile::tempdir().unwrap();
        let database = dir.path().join("memory.sqlite");
        let service = Arc::new(Service::open(&database, lease).unwrap());
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (stop, stopped) = oneshot::channel::<()>();
        let thread = std::thread::spawn(move || {
            let runtime = tokio::runtime::Runtime::new().unwrap();
            runtime.block_on(async move {
                let listener = tokio::net::TcpListener::from_std(listener).unwrap();
                let shutdown = async {
                    let _ = stopped.await;
                };
                server::serve(vec![listener], service, gate, shutdown)
                    .await
                    .unwrap();
            });
        });
        Self {
            url,
            token,
            database,
            stop: Some(stop),
            thread: Some(thread),
            _dir: dir,
        }
    }

    /// A client that sends [`Server::token`].
    pub fn client(&self, bank: &str) -> Client {
        Client::new(&self.url, &bank.parse().unwrap(), "mnem", Some(&self.token))
    }

    /// A client that sends no token.
    pub fn anonymous(&self, bank: &str) -> Client {
        Client::new(&self.url, &bank.parse().unwrap(), "mnem", None)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.stop.take().unwrap().send(());
        let _ = self.thread.take().unwrap().join();
    }
}

pub fn ok(answer: Answer) -> String {
    assert!(answer.ok, "{}: {}", answer.status, answer.body);
    answer.body
}

pub fn prompted(reply: &str) -> Option<String> {
    let line = reply
        .lines()
        .find(|line| line.starts_with("Save it: mnem nap "))?;
    Some(line.split(' ').nth(4).unwrap().to_owned())
}
