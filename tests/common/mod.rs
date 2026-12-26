#![allow(dead_code)]

pub mod tailscaled;

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use mnemosyne::api::{Note, WakeQuery};
use mnemosyne::auth::{self, Access, Gate, Names, Password, Tokens, Whois};
use mnemosyne::client::{Answer, Client};
use mnemosyne::identity::Identity;
use mnemosyne::server::{self, Certificate};
use mnemosyne::service::Service;
use tempfile::TempDir;
use tokio::sync::oneshot;
use uuid::Uuid;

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
        Self::build(lease, access, password, None, None)
    }

    pub fn with_tls(certificate: Certificate) -> Self {
        let certificate = Some(certificate);
        Self::build(Duration::ZERO, Access::Password, None, certificate, None)
    }

    /// A server of the dashboard in `web`.
    pub fn with_web(access: Access, password: Option<Password>, web: PathBuf) -> Self {
        Self::build(Duration::ZERO, access, password, None, Some(web))
    }

    fn build(
        lease: Duration,
        access: Access,
        password: Option<Password>,
        certificate: Option<Certificate>,
        web: Option<PathBuf>,
    ) -> Self {
        let (token, line) = auth::mint(AGENT).unwrap();
        let whois = Whois {
            socket: "/nonexistent/tailscaled.sock".into(),
            capability: None,
        };
        let tokens = Tokens::parse(&line).unwrap();
        let gate = Gate::new(access, tokens, password, whois, Names::default());
        Self::behind(gate, token, lease, certificate, web)
    }

    /// A server behind `gate`, which lets `token` in as [`AGENT`].
    pub fn behind(
        gate: Gate,
        token: String,
        lease: Duration,
        certificate: Option<Certificate>,
        web: Option<PathBuf>,
    ) -> Self {
        let gate = Arc::new(gate);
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
                server::serve(
                    vec![listener],
                    certificate,
                    service,
                    gate,
                    web.as_deref(),
                    shutdown,
                )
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
        self.connect(bank, Some(&self.token), &Identity::default())
    }

    /// A client that sends no token.
    pub fn anonymous(&self, bank: &str) -> Client {
        self.connect(bank, None, &Identity::default())
    }

    /// A client that is an agent in `project`, in the conversation `session`.
    pub fn agent(&self, bank: &str, project: &str, session: &str) -> Client {
        let identity = Identity {
            agent: "claude-code".to_owned(),
            project: project.to_owned(),
            session: session.to_owned(),
        };
        self.connect(bank, Some(&self.token), &identity)
    }

    pub fn connect(&self, bank: &str, token: Option<&str>, identity: &Identity) -> Client {
        Client::new(&self.url, &bank.parse().unwrap(), "mnem", token, identity)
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

pub fn new_note(text: &str) -> Note {
    Note {
        texts: vec![text.to_owned()],
        request: Uuid::now_v7(),
        at: None,
    }
}

/// Saves `text` and returns the reply.
pub fn note(client: &Client, text: &str) -> String {
    ok(client.note(&new_note(text)).unwrap())
}

pub fn wake(client: &Client) -> String {
    ok(client.wake(&WakeQuery::default()).unwrap())
}

/// The day a memory saved now is dated.
pub fn today() -> String {
    jiff::ZonedDateTime::now().date().to_string()
}

/// Who wrote each memory of every bank, in order.
pub fn writers(database: &std::path::Path) -> Vec<String> {
    let db = rusqlite::Connection::open(database).unwrap();
    let mut rows = db
        .prepare(
            "SELECT node FROM memories JOIN origins ON origins.id = memories.origin
             ORDER BY memories.bank, memories.id",
        )
        .unwrap();
    rows.query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}
