//! What the server goes by. A tailnet node is let in by its address, and a web page can make a
//! browser on that node send requests from it: the page points a name of its own at the
//! server's address, and to the browser the server is then part of that page's site. Such a
//! request still carries the page's name, so a name the server does not know turns it away.

use std::net::IpAddr;

use axum::http::{HeaderMap, header};

/// The public names the server answers to, beside those no web page can have: addresses, names
/// with no dot, and names under `ts.net`, which only tailscale hands out.
#[derive(Clone, Debug, Default)]
pub struct Names(Vec<String>);

impl Names {
    pub fn new(names: Vec<String>) -> Self {
        Self(names)
    }

    /// The host a request names, if it is not the server.
    pub fn stranger(&self, headers: &HeaderMap) -> Option<String> {
        let host = headers.get(header::HOST)?.to_str().ok()?;
        let host = without_port(host);
        let name = host.trim_end_matches('.').to_ascii_lowercase();
        let own = name.parse::<IpAddr>().is_ok()
            || !name.contains('.')
            || name.ends_with(".ts.net")
            || self.0.iter().any(|own| own.eq_ignore_ascii_case(&name));
        (!own).then(|| host.to_owned())
    }
}

/// `host` of `host:port`, and `::1` of `[::1]:port`.
fn without_port(host: &str) -> &str {
    if let Some((address, _)) = host.strip_prefix('[').and_then(|host| host.split_once(']')) {
        return address;
    }
    host.rsplit_once(':').map_or(host, |(host, _)| host)
}
