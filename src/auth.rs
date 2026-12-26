//! Who may use the server. [`Gate::admit`] does the IO a request needs, asking tailscaled who
//! the caller is and checking its token, session or pass, and [`decide`] reads the answer
//! against the access table. [`doors`] is how someone off the tailnet comes by a pass.

mod access;
pub mod doors;
mod name;
pub mod passes;
mod password;
mod session;
mod token;
mod whois;

use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::{HeaderMap, header};

pub use access::{Access, Credential, Denied, Op, Peer, Principal, Rule, decide};
pub use name::Names;
pub use password::{GUESSES, Password, hash};
pub use session::LIFETIME;
pub use token::{Tokens, mint};
pub use whois::{SOCKET, Whois, on_tailnet};

use crate::api::BankName;
use crate::clock;
use doors::Doors;
use passes::Holder;
use password::Guesses;
use session::Sessions;

/// The cookie of a browser signed in with the password.
pub const COOKIE: &str = "mnemosyne_session";

/// The connection a request came over.
#[derive(Clone, Copy, Debug)]
pub struct Line {
    pub from: SocketAddr,
    pub tls: bool,
}

impl From<SocketAddr> for Line {
    /// One without TLS.
    fn from(from: SocketAddr) -> Self {
        Self { from, tls: false }
    }
}

pub struct Gate {
    access: Access,
    tokens: Tokens,
    password: Option<Password>,
    whois: Whois,
    names: Names,
    proxies: Vec<IpAddr>,
    doors: Option<Arc<Doors>>,
    sessions: Sessions,
    guesses: Guesses,
}

/// Whoever sent a request, and what they may do.
#[derive(Clone, Debug)]
pub struct Guest {
    access: Access,
    peer: Peer,
    credential: Option<Credential>,
    /// What is wrong with the name they called the server by, if anything is.
    misnamed: Option<Denied>,
}

impl Guest {
    /// Who the guest is let in as, if it may do `op`. A node let in by its address alone also has
    /// to call the server by one of its [`Names`].
    pub fn may(&self, op: Op) -> Result<Principal, Denied> {
        let principal = decide(self.access, &self.peer, self.credential.as_ref(), op)?;
        match (&principal, &self.misnamed) {
            (Principal::Node(_), Some(denied)) => Err(denied.clone()),
            _ => Ok(principal),
        }
    }

    /// The tailnet node the guest is on, for what only one may do: say who else gets in.
    pub fn node(&self) -> Result<&str, Denied> {
        match (&self.peer, &self.misnamed) {
            (Peer::Tailnet { granted: true, .. }, Some(denied)) => Err(denied.clone()),
            (Peer::Tailnet { node, granted }, _) => match granted {
                true => Ok(node),
                false => Err(Denied::NotGranted(node.clone())),
            },
            (Peer::Elsewhere, _) => Err(Denied::OffTailnet),
        }
    }
}

/// Why signing in failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SignIn {
    /// The server takes no password: it answers only its tailnet, or has none set.
    NoPassword,
    Wrong,
    /// Too many wrong guesses lately; try again after this long.
    TooMany(Duration),
    Broken(String),
}

impl Gate {
    pub fn new(
        access: Access,
        tokens: Tokens,
        password: Option<Password>,
        whois: Whois,
        names: Names,
    ) -> Self {
        Self {
            access,
            tokens,
            password,
            whois,
            names,
            proxies: Vec::new(),
            doors: None,
            sessions: Sessions::default(),
            guesses: Guesses::default(),
        }
    }

    /// Whether someone can sign in at `/auth/login`.
    pub fn takes_password(&self) -> bool {
        self.access.rule().credentials && self.password.is_some()
    }

    /// The same gate behind reverse proxies at `proxies`, which it trusts to say who called them:
    /// a caller of theirs is on the tailnet when the address they name is.
    pub fn behind(mut self, proxies: Vec<IpAddr>) -> Self {
        self.proxies = proxies;
        self
    }

    /// The same gate with `doors` for those off the tailnet.
    pub fn with_doors(mut self, doors: Doors) -> Self {
        self.doors = Some(Arc::new(doors));
        self
    }

    pub fn doors(&self) -> Option<&Arc<Doors>> {
        self.doors.as_ref()
    }

    /// Who a request over `line` with `headers` is, if it may do `op`.
    pub async fn admit(
        &self,
        line: impl Into<Line>,
        headers: &HeaderMap,
        op: Op,
    ) -> Result<Principal, Denied> {
        self.meet(line, headers, None).await.may(op)
    }

    /// Finds out who sent a request over `line` with `headers`: to use `bank` over MCP, or for
    /// anything else without one. Tailscale is asked only when the access mode lets tailnet
    /// nodes in, and only about a tailnet address.
    pub async fn meet(
        &self,
        line: impl Into<Line>,
        headers: &HeaderMap,
        bank: Option<&BankName>,
    ) -> Guest {
        let line = line.into();
        let rule = self.access.rule();
        let peer = match self
            .address(line.from.ip(), headers)
            .filter(|_| rule.tailnet)
        {
            Some(address) => self.whois.peer(address).await,
            None => Peer::Elsewhere,
        };
        let mut credential = rule.credentials.then(|| self.credential(headers)).flatten();
        let settled = matches!(peer, Peer::Tailnet { granted: true, .. })
            || matches!(credential, Some(Credential::Token(_) | Credential::Session));
        if !settled && let Some(holder) = self.holder(headers, bank).await {
            credential = Some(Credential::Pass(holder));
        }
        Guest {
            access: self.access,
            peer,
            credential,
            misnamed: self.names.stranger(headers, self.https(line, headers)),
        }
    }

    fn trusts(&self, peer: IpAddr) -> bool {
        self.proxies.contains(&peer.to_canonical())
    }

    /// Where a request comes from: the peer, or the one a trusted proxy had as its own. A proxy
    /// adds that at the end of `X-Forwarded-For`, and whatever stands before it is hearsay. One
    /// that is not trusted says that the peer is not who asks, and nothing says who does.
    fn address(&self, peer: IpAddr, headers: &HeaderMap) -> Option<IpAddr> {
        let mut chains = headers.get_all("x-forwarded-for").iter();
        if !self.trusts(peer) {
            return chains.next().is_none().then_some(peer);
        }
        let chain = chains.next_back()?.to_str().ok()?;
        chain.rsplit(',').next()?.trim().parse().ok()
    }

    /// Whether a request came over https, here or to a trusted proxy. One that does not say is
    /// taken to serve nothing else.
    fn https(&self, line: Line, headers: &HeaderMap) -> bool {
        let plain = headers
            .get("x-forwarded-proto")
            .is_some_and(|proto| proto == "http");
        line.tls || (self.trusts(line.from.ip()) && !plain)
    }

    /// Whose pass a request carries, if it is good for what it asks. A browser's comes as a
    /// cookie and opens no MCP, an app's as a bearer token and opens its bank over MCP alone.
    async fn holder(&self, headers: &HeaderMap, bank: Option<&BankName>) -> Option<Holder> {
        let doors = Arc::clone(self.doors.as_ref()?);
        let key = match bank {
            Some(_) => bearer(headers)?.to_owned(),
            None => cookie(headers, &doors.addresses.cookie(doors::PASS))?.to_owned(),
        };
        let found =
            tokio::task::spawn_blocking(move || doors.passes.holder(&key, clock::now())).await;
        let holder = match found {
            Ok(Ok(pass)) => pass?.holder,
            Ok(Err(error)) => {
                eprintln!("mnemosyned: cannot look a pass up: {error}");
                return None;
            }
            Err(_) => return None,
        };
        let fits = match (&holder, bank) {
            (Holder::Browser, None) => true,
            (Holder::App { bank: own, .. }, Some(bank)) => own == bank,
            _ => false,
        };
        fits.then_some(holder)
    }

    /// A bearer token counts whether or not the server knows it; a session cookie the server
    /// has forgotten counts as none, since a browser sends it without being asked.
    fn credential(&self, headers: &HeaderMap) -> Option<Credential> {
        if let Some(token) = bearer(headers) {
            return Some(match self.tokens.name(token) {
                Some(name) => Credential::Token(name.to_owned()),
                None => Credential::Wrong,
            });
        }
        cookie(headers, COOKIE)
            .filter(|id| self.sessions.live(id, Instant::now()))
            .map(|_| Credential::Session)
    }

    /// A new session's id when `attempt` is the password.
    pub async fn sign_in(self: &Arc<Self>, attempt: String) -> Result<String, SignIn> {
        if !self.takes_password() {
            return Err(SignIn::NoPassword);
        }
        let now = Instant::now();
        let guess = self.guesses.take(now).map_err(SignIn::TooMany)?;
        let gate = Arc::clone(self);
        let checked = tokio::task::spawn_blocking(move || {
            gate.password.as_ref().is_some_and(|p| p.matches(&attempt))
        })
        .await;
        match checked {
            Ok(true) => {
                guess.right();
                self.sessions.start(now).map_err(SignIn::Broken)
            }
            Ok(false) => Err(SignIn::Wrong),
            Err(error) => Err(SignIn::Broken(error.to_string())),
        }
    }

    /// Ends the session and the pass `headers` carry, if any.
    pub async fn sign_out(&self, headers: &HeaderMap) {
        if let Some(id) = cookie(headers, COOKIE) {
            self.sessions.end(id);
        }
        let Some(doors) = self.doors.clone() else {
            return;
        };
        if let Some(key) = cookie(headers, &doors.addresses.cookie(doors::PASS)) {
            let key = key.to_owned();
            let left = tokio::task::spawn_blocking(move || doors.passes.leave(&key)).await;
            if let Ok(Err(error)) = left {
                eprintln!("mnemosyned: cannot end a pass: {error}");
            }
        }
    }
}

/// The bearer token a request carries.
pub fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, token) = value.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| token.trim())
        .filter(|token| !token.is_empty())
}

/// The cookie `name` a request carries.
pub fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        // another site of the domain may set one that is no text, next to the server's own
        .flat_map(|value| value.as_bytes().split(|byte| *byte == b';'))
        .filter_map(|pair| std::str::from_utf8(pair).ok()?.trim().split_once('='))
        .find(|(own, _)| *own == name)
        .map(|(_, value)| value.trim())
}
