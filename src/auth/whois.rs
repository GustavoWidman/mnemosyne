//! Who is calling from the tailnet. WireGuard vouches for a peer's tailnet address, and
//! tailscaled's LocalAPI `whois` names the node behind it and the app capabilities the tailnet
//! policy grants that node toward this one.

use std::collections::HashMap;
use std::net::IpAddr;
use std::path::PathBuf;
use std::time::Duration;

use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::UnixStream;

use super::access::Peer;

/// Where tailscaled listens for its LocalAPI unless told otherwise.
pub const SOCKET: &str = if cfg!(target_os = "macos") {
    "/var/run/tailscaled.socket"
} else {
    "/run/tailscale/tailscaled.sock"
};

const PATIENCE: Duration = Duration::from_secs(2);
const ANSWER_BYTES: u64 = 1 << 20;

/// Whether `ip` is in tailscale's address ranges, 100.64.0.0/10 and fd7a:115c:a1e0::/48.
pub fn on_tailnet(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => {
            let [a, b, ..] = ip.octets();
            a == 100 && (64..128).contains(&b)
        }
        IpAddr::V6(ip) => ip.segments()[..3] == [0xfd7a, 0x115c, 0xa1e0],
    }
}

#[derive(Clone, Debug)]
pub struct Whois {
    pub socket: PathBuf,
    /// The app capability a node must be granted, if any.
    pub capability: Option<String>,
}

impl Whois {
    /// Who is at `ip`. Anything but a tailnet address tailscaled names a node at is
    /// [`Peer::Elsewhere`], a tailscaled that cannot be asked included.
    pub async fn peer(&self, ip: IpAddr) -> Peer {
        let ip = ip.to_canonical();
        if !on_tailnet(ip) {
            return Peer::Elsewhere;
        }
        match tokio::time::timeout(PATIENCE, self.ask(ip)).await {
            Ok(Ok(Some(peer))) => peer,
            Ok(Ok(None)) => Peer::Elsewhere,
            Ok(Err(error)) => {
                eprintln!("mnemosyned: cannot tell who {ip} is: {error}");
                Peer::Elsewhere
            }
            Err(_) => {
                eprintln!("mnemosyned: cannot tell who {ip} is: tailscaled did not answer");
                Peer::Elsewhere
            }
        }
    }

    async fn ask(&self, ip: IpAddr) -> Result<Option<Peer>, String> {
        let socket = self.socket.display();
        let mut stream = UnixStream::connect(&self.socket)
            .await
            .map_err(|error| format!("{socket}: {error}"))?;
        let request = format!(
            "GET /localapi/v0/whois?addr={ip} HTTP/1.0\r\nHost: local-tailscaled.sock\r\n\r\n"
        );
        stream
            .write_all(request.as_bytes())
            .await
            .map_err(|error| format!("{socket}: {error}"))?;
        let mut answer = Vec::new();
        stream
            .take(ANSWER_BYTES)
            .read_to_end(&mut answer)
            .await
            .map_err(|error| format!("{socket}: {error}"))?;

        let split = answer.windows(4).position(|window| window == b"\r\n\r\n");
        let (head, body) = match split {
            Some(at) => (&answer[..at], &answer[at + 4..]),
            None => return Err("tailscaled answered something other than http".to_owned()),
        };
        let status = String::from_utf8_lossy(head)
            .split_whitespace()
            .nth(1)
            .and_then(|code| code.parse::<u16>().ok());
        match status {
            Some(200) => self.parse(body).map(Some),
            Some(404) => Ok(None),
            _ => Err(format!(
                "tailscaled answered {}",
                String::from_utf8_lossy(head).lines().next().unwrap_or("")
            )),
        }
    }

    /// The LocalAPI's whois answer. A tagged node has no user, only its tags, and is still
    /// named by its node name.
    fn parse(&self, json: &[u8]) -> Result<Peer, String> {
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Answer {
            node: Node,
            #[serde(default)]
            cap_map: Option<HashMap<String, serde_json::Value>>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Node {
            name: String,
        }

        let answer: Answer = serde_json::from_slice(json)
            .map_err(|error| format!("tailscaled's whois answer does not parse: {error}"))?;
        let node = answer
            .node
            .name
            .split('.')
            .next()
            .filter(|label| !label.is_empty())
            .ok_or("tailscaled's whois answer names no node")?;
        let granted = self.capability.as_ref().is_none_or(|capability| {
            answer
                .cap_map
                .is_some_and(|granted| granted.contains_key(capability))
        });
        Ok(Peer::Tailnet {
            node: node.to_owned(),
            granted,
        })
    }
}
