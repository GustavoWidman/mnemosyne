//! The doors off the tailnet: how a browser or an app anywhere gets a [pass](super::passes) from
//! someone on the tailnet. Both start on a public address, are sent to the tailnet one, where
//! the server knows who is asking by where they call from, and come back with a code that is good
//! once, for a minute, and only together with a secret that never left whoever started.
//!
//! For an app this is OAuth 2.1 as MCP asks for it, with the page on the tailnet as the consent
//! screen. An app is known by its client ID metadata document, and the ones known are [`APPS`]:
//! the server never fetches a document, so nobody can make it fetch anything.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use axum::http::Uri;
use base64::Engine;
use base64::prelude::BASE64_URL_SAFE_NO_PAD;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::passes::Passes;
use super::token::digest;
pub(crate) use super::token::secret;
use crate::api::BankName;

/// How long a code waits to be traded.
const PATIENCE: Duration = Duration::from_secs(60);

/// The cookie of a browser with a pass.
pub const PASS: &str = "mnemosyne_pass";
/// The cookie of a browser on its way to a pass: the secret its code is good with.
pub const ENTER: &str = "mnemosyne_enter";

/// An app that may ask to be let in.
#[derive(Debug, PartialEq, Eq)]
pub struct App {
    /// The address of its client ID metadata document, which is its `client_id`.
    pub id: &'static str,
    /// What the server records as the source of what it writes.
    pub name: &'static str,
    /// Where it takes its codes.
    pub back: &'static str,
}

impl App {
    /// The host its answers go to.
    pub fn host(&self) -> &'static str {
        let host = self.back.split("://").nth(1).unwrap_or(self.back);
        host.split('/').next().unwrap_or(host)
    }
}

/// Claude's one client for its web, desktop and phone apps and for the agents it runs in the
/// cloud, as <https://claude.com/docs/connectors/building/authentication> describes it.
pub const APPS: &[App] = &[App {
    id: "https://claude.ai/oauth/mcp-oauth-client-metadata",
    name: "claude",
    back: "https://claude.ai/api/mcp/auth_callback",
}];

/// The server's addresses, each as `https://host` with a port if it has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Addresses {
    /// The dashboard, where anyone reaches it.
    pub site: String,
    /// What apps connect to.
    pub apps: String,
    /// The address only the tailnet reaches.
    pub tailnet: String,
}

impl Addresses {
    pub fn new(site: &str, apps: Option<&str>, tailnet: &str) -> Result<Self, String> {
        Ok(Self {
            site: origin(site)?,
            apps: origin(apps.unwrap_or(site))?,
            tailnet: origin(tailnet)?,
        })
    }

    /// The MCP address of `bank`, which is also what a pass for it is good for.
    pub fn resource(&self, bank: &BankName) -> String {
        format!("{}/mcp/{bank}", self.apps)
    }

    /// Where an app reads who to ask for a pass for `bank`.
    pub fn metadata(&self, bank: &BankName) -> String {
        format!(
            "{}/.well-known/oauth-protected-resource/mcp/{bank}",
            self.apps
        )
    }

    /// The names in the site's and the apps' addresses.
    pub fn names(&self) -> Vec<String> {
        let host = |address: &str| {
            let uri: Uri = address.parse().ok()?;
            uri.host().map(str::to_owned)
        };
        [&self.site, &self.apps]
            .into_iter()
            .filter_map(|address| host(address))
            .collect()
    }

    /// What the site calls its cookie `name`. Over https, `__Host-` keeps every other site of the
    /// domain from setting it.
    pub fn cookie(&self, name: &str) -> String {
        match self.site.starts_with("https:") {
            true => format!("__Host-{name}"),
            false => name.to_owned(),
        }
    }
}

/// `text` as `scheme://host:port`, if that is all it is. Plain http is for this machine alone.
fn origin(text: &str) -> Result<String, String> {
    let wrong = || format!("{text}: expected an address like https://memory.example.com");
    let uri: Uri = text.parse().map_err(|_| wrong())?;
    let (Some(scheme), Some(authority)) = (uri.scheme_str(), uri.authority()) else {
        return Err(wrong());
    };
    let host = authority.host();
    let here = host == "localhost"
        || host
            .trim_matches(['[', ']'])
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    let plain = uri.path() == "/" && uri.query().is_none() && !authority.as_str().contains('@');
    match plain && (scheme == "https" || (scheme == "http" && here)) {
        true => Ok(format!("{scheme}://{authority}").to_ascii_lowercase()),
        false => Err(wrong()),
    }
}

/// What an app asks for when it sends someone to connect it: an OAuth authorization request.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ask {
    pub response_type: String,
    pub client_id: String,
    pub redirect_uri: String,
    pub code_challenge: String,
    pub code_challenge_method: String,
    pub resource: String,
    pub scope: String,
    pub state: Option<String>,
}

/// An [`Ask`] that holds up.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asked {
    pub app: &'static App,
    pub bank: BankName,
    challenge: String,
    state: Option<String>,
}

/// What a code is traded for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Promise {
    Browser {
        node: String,
    },
    App {
        app: &'static App,
        bank: BankName,
        writes: bool,
        node: String,
    },
}

#[derive(Debug)]
struct Code {
    promise: Promise,
    challenge: String,
    ends: Instant,
}

#[derive(Debug)]
pub struct Doors {
    pub addresses: Addresses,
    pub passes: Passes,
    codes: Mutex<HashMap<[u8; 32], Code>>,
}

impl Doors {
    pub fn new(addresses: Addresses, passes: Passes) -> Self {
        Self {
            addresses,
            passes,
            codes: Mutex::default(),
        }
    }

    /// Checks what an app asks for, or says what is wrong with it.
    pub fn read(&self, ask: &Ask) -> Result<Asked, String> {
        let app = self.app(&ask.client_id).ok_or_else(|| {
            format!(
                "This memory server does not know the app {}.",
                ask.client_id
            )
        })?;
        if ask.redirect_uri != app.back {
            return Err(format!(
                "{} does not take its answers at {}.",
                app.name, ask.redirect_uri
            ));
        }
        let hashed = ask.code_challenge_method == "S256" && hashed(&ask.code_challenge);
        if ask.response_type != "code" || !hashed {
            return Err(format!(
                "{} did not ask the way OAuth 2.1 has it, for a code with an S256 challenge.",
                app.name
            ));
        }
        let bank = ask
            .resource
            .strip_prefix(&format!("{}/mcp/", self.addresses.apps))
            .and_then(|bank| bank.parse::<BankName>().ok())
            .ok_or_else(|| {
                format!(
                    "There is no memory at {}. It is at {}/mcp/ and the memory's name.",
                    ask.resource, self.addresses.apps
                )
            })?;
        Ok(Asked {
            app,
            bank,
            challenge: ask.code_challenge.clone(),
            state: ask.state.clone(),
        })
    }

    /// An app by its `client_id`.
    pub fn app(&self, id: &str) -> Option<&'static App> {
        APPS.iter().find(|app| app.id == id)
    }

    /// Lets the app in to read, and to write if `writes`, as `node` said. Returns where the
    /// browser takes the answer.
    pub fn allow(&self, asked: Asked, writes: bool, node: String) -> Result<String, String> {
        let promise = Promise::App {
            app: asked.app,
            bank: asked.bank.clone(),
            writes,
            node,
        };
        let code = self.promise(promise, asked.challenge.clone())?;
        Ok(self.back(&asked, ("code", &code)))
    }

    /// Where the browser tells the app that it was turned away.
    pub fn refuse(&self, asked: &Asked) -> String {
        self.back(asked, ("error", "access_denied"))
    }

    fn back(&self, asked: &Asked, (name, value): (&str, &str)) -> String {
        let mut query = form_urlencoded::Serializer::new(String::new());
        query.append_pair(name, value);
        if let Some(state) = &asked.state {
            query.append_pair("state", state);
        }
        query.append_pair("iss", &self.addresses.apps);
        format!("{}?{}", asked.app.back, query.finish())
    }

    /// A code for `promise`, good for whoever knows the secret `challenge` was made from.
    pub fn promise(&self, promise: Promise, challenge: String) -> Result<String, String> {
        let code = secret()?;
        let now = Instant::now();
        let mut codes = self.codes();
        codes.retain(|_, code| code.ends > now);
        codes.insert(
            digest(&code),
            Code {
                promise,
                challenge,
                ends: now + PATIENCE,
            },
        );
        Ok(code)
    }

    /// Trades `code` for its promise. A code is gone after one try, right or wrong.
    pub fn redeem(&self, code: &str, verifier: &str) -> Option<Promise> {
        let code = self.codes().remove(&digest(code))?;
        let good = code.ends > Instant::now() && code.challenge == challenge(verifier);
        good.then_some(code.promise)
    }

    fn codes(&self) -> MutexGuard<'_, HashMap<[u8; 32], Code>> {
        self.codes
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Whether `challenge` looks like an S256 one.
pub fn hashed(challenge: &str) -> bool {
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_');
    challenge.len() == 43 && challenge.bytes().all(plain)
}

/// The S256 challenge of `verifier`, as RFC 7636 has it.
pub fn challenge(verifier: &str) -> String {
    BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}
