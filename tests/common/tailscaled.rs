//! A fake tailscaled, which answers whois on a unix socket as tailscale 1.104 does.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::IpAddr;
use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

pub const CAPABILITY: &str = "example.com/cap/mnemosyne";

/// A node its user signed in, as `CapMap` sits in whois.
pub fn node(name: &str, login: &str, cap_map: &str) -> String {
    format!(
        r#"{{
  "Node": {{ "ID": 1, "Name": "{name}.tail0000.ts.net.", "Addresses": ["100.64.0.1/32"] }},
  "UserProfile": {{ "ID": 2, "LoginName": "{login}", "DisplayName": "Someone" }},
  "CapMap": {cap_map}
}}"#
    )
}

pub fn granted() -> String {
    format!(r#"{{ "{CAPABILITY}": [{{}}], "example.com/cap/other": [{{ "x": 1 }}] }}"#)
}

pub struct Tailscaled {
    pub socket: PathBuf,
    pub asked: Arc<AtomicUsize>,
    _dir: tempfile::TempDir,
}

/// Answers whois for each address in `answers` with its status and body, and 404 for the rest,
/// as tailscaled does for an address it knows no peer at.
pub fn tailscaled(answers: HashMap<IpAddr, (u16, String)>) -> Tailscaled {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("tailscaled.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let asked = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&asked);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            counted.fetch_add(1, Ordering::SeqCst);
            let mut request = Vec::new();
            while !request.ends_with(b"\r\n\r\n") {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            let request = String::from_utf8(request).unwrap();
            assert!(
                request.contains("\r\nHost: local-tailscaled.sock\r\n"),
                "{request}"
            );
            let addr = request
                .split_whitespace()
                .nth(1)
                .and_then(|path| path.strip_prefix("/localapi/v0/whois?addr="))
                .unwrap();
            let ip: IpAddr = addr.parse().unwrap();
            let (status, body) = answers
                .get(&ip)
                .cloned()
                .unwrap_or((404, format!("no match for IP:port {ip}")));
            let reply =
                format!("HTTP/1.0 {status} X\r\nContent-Type: application/json\r\n\r\n{body}");
            stream.write_all(reply.as_bytes()).unwrap();
        }
    });
    Tailscaled {
        socket,
        asked,
        _dir: dir,
    }
}
