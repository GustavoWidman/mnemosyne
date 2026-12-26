//! Who may use the server. [`Gate::admit`] does the IO a request needs, asking tailscaled who
//! the connection's peer is and checking its token or session, and [`decide`] reads the answer
//! against the access table.

mod access;
mod name;
mod password;
mod session;
mod token;
mod whois;

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::http::{HeaderMap, header};

pub use access::{Access, Credential, Denied, Op, Peer, Principal, Rule, decide};
pub use name::Names;
pub use password::{GUESSES, Password, hash};
pub use session::LIFETIME;
pub use token::{Tokens, mint};
pub use whois::{SOCKET, Whois, on_tailnet};

use password::Guesses;
use session::Sessions;

/// The cookie a signed-in browser carries.
pub const COOKIE: &str = "mnemosyne_session";

pub struct Gate {
    access: Access,
    tokens: Tokens,
    password: Option<Password>,
    whois: Whois,
    names: Names,
    sessions: Sessions,
    guesses: Guesses,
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
            sessions: Sessions::default(),
            guesses: Guesses::default(),
        }
    }

    /// Whether someone can sign in at `/auth/login`.
    pub fn takes_password(&self) -> bool {
        self.access.rule().credentials && self.password.is_some()
    }

    /// Who a request from `from` with `headers` is, if it may do `op`. Tailscale is asked only
    /// when the access mode lets tailnet nodes in, and only about a tailnet address. A node let
    /// in by its address alone also has to call the server by one of its [`Names`].
    pub async fn admit(
        &self,
        from: SocketAddr,
        headers: &HeaderMap,
        op: Op,
    ) -> Result<Principal, Denied> {
        let rule = self.access.rule();
        let peer = match rule.tailnet {
            true => self.whois.peer(from.ip()).await,
            false => Peer::Elsewhere,
        };
        let credential = rule.credentials.then(|| self.credential(headers)).flatten();
        let principal = decide(self.access, peer, credential, op)?;
        match (&principal, self.names.stranger(headers)) {
            (Principal::Node(_), Some(host)) => Err(Denied::Misnamed(host)),
            _ => Ok(principal),
        }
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
        session(headers)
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

    /// Ends the session `headers` carry, if any.
    pub fn sign_out(&self, headers: &HeaderMap) {
        if let Some(id) = session(headers) {
            self.sessions.end(id);
        }
    }
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(header::AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, token) = value.split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then(|| token.trim())
        .filter(|token| !token.is_empty())
}

fn session(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == COOKIE)
        .map(|(_, id)| id.trim())
}
