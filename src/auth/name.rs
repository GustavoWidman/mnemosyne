//! What the server goes by. A tailnet node is let in by its address, and a web page can make a
//! browser on that node send requests from it: the page points a name of its own at the
//! server's address, and to the browser the server is then part of that page's site. Such a
//! request still carries the page's name, so a name the server does not know turns it away.

use std::net::IpAddr;

use axum::http::{HeaderMap, header};

use super::Denied;

/// The names the server answers to, beside those no web page can have: addresses and `localhost`,
/// and over https names under `ts.net`, which only tailscale hands out certificates for.
#[derive(Clone, Debug, Default)]
pub struct Names {
    any: Vec<String>,
    https: Vec<String>,
}

impl Names {
    /// `any` counts over plain http too, and `https` over https alone. A network whose dns lies
    /// can put a page of its own at any name, one under `ts.net` included, but not with the
    /// name's certificate.
    pub fn new(any: Vec<String>, https: Vec<String>) -> Self {
        Self { any, https }
    }

    /// Why the host a request names is not the server, if it is not. `https` says whether the
    /// request came over it.
    pub fn stranger(&self, headers: &HeaderMap, https: bool) -> Option<Denied> {
        let host = headers.get(header::HOST)?;
        let Ok(host) = host.to_str() else {
            return Some(Denied::Misnamed(format!("{host:?}")));
        };
        let host = without_port(host);
        let name = host.trim_end_matches('.').to_ascii_lowercase();
        let known = |names: &[String]| names.iter().any(|own| own.eq_ignore_ascii_case(&name));
        let own = name.parse::<IpAddr>().is_ok() || name == "localhost" || known(&self.any);
        match (own, name.ends_with(".ts.net") || known(&self.https)) {
            (true, _) => None,
            (false, true) if https => None,
            (false, true) => Some(Denied::Plain(host.to_owned())),
            (false, false) => Some(Denied::Misnamed(host.to_owned())),
        }
    }
}

/// `host` of `host:port`, and `::1` of `[::1]:port`.
fn without_port(host: &str) -> &str {
    if let Some((address, _)) = host.strip_prefix('[').and_then(|host| host.split_once(']')) {
        return address;
    }
    host.rsplit_once(':').map_or(host, |(host, _)| host)
}
