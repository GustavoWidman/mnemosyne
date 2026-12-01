//! A real `mnemosyned` on an ephemeral port over a temporary database, for one test.

// each test crate uses part of this module
#![allow(dead_code)]

use std::sync::Arc;
use std::time::Duration;

use mnemosyne::client::{Answer, Client};
use mnemosyne::server;
use mnemosyne::service::Service;
use tempfile::TempDir;
use tokio::sync::oneshot;

pub struct Server {
    pub url: String,
    stop: Option<oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
    _dir: TempDir,
}

impl Server {
    /// Starts a server that hands each compression to one agent for `lease`.
    pub fn start(lease: Duration) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let service = Arc::new(Service::open(&dir.path().join("memory.sqlite"), lease).unwrap());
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
                server::serve(listener, service, shutdown).await.unwrap();
            });
        });
        Self {
            url,
            stop: Some(stop),
            thread: Some(thread),
            _dir: dir,
        }
    }

    /// A client of `bank`, as the program `mnem` on the machine `source`.
    pub fn client(&self, bank: &str, source: &str) -> Client {
        Client::new(&self.url, &bank.parse().unwrap(), "mnem", source)
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.stop.take().unwrap().send(());
        let _ = self.thread.take().unwrap().join();
    }
}

/// The reply text of a 2xx answer; any other status fails the test.
pub fn ok(answer: Answer) -> String {
    assert!(answer.ok, "{}: {}", answer.status, answer.body);
    answer.body
}

/// The block a reply asks to compress, from its `Save it: mnem nap <block> ...` line.
pub fn prompted(reply: &str) -> Option<String> {
    let line = reply
        .lines()
        .find(|line| line.starts_with("Save it: mnem nap "))?;
    Some(line.split(' ').nth(4).unwrap().to_owned())
}
