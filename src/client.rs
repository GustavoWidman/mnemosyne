//! A blocking client for one bank on a `mnemosyned`.

use std::time::Duration;

use serde::Serialize;
use ureq::Agent;
use ureq::http::Response;

use crate::api::{self, BankName, Note, Rows, Search, WakeQuery};
use crate::identity::Identity;

/// How long the server's machine may take to accept a connection. A tailnet path that has to
/// be found first takes a second or two.
const CONNECT: Duration = Duration::from_secs(4);
const TIMEOUT: Duration = Duration::from_secs(30);
/// For a whole bank, in or out.
const BULK_TIMEOUT: Duration = Duration::from_secs(600);

const REPLY_BYTES: u64 = 1 << 30;

/// The server's reply: `ok` for 2xx, and the text either way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub ok: bool,
    pub status: u16,
    pub body: String,
}

/// The server did not answer: refused connection, timeout, a reply cut short, or a server that
/// answers its tailnet to a machine that is off it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreachable(pub String);

pub struct Client {
    agent: Agent,
    bank: String,
    headers: Vec<(&'static str, String)>,
}

impl Client {
    /// A client for `bank` on the server at `url`, sending `token` as a bearer token when
    /// given. `program` is what replies start the commands they name with.
    pub fn new(
        url: &str,
        bank: &BankName,
        program: &str,
        token: Option<&str>,
        identity: &Identity,
    ) -> Self {
        let agent = Agent::config_builder()
            .http_status_as_error(false)
            .timeout_connect(Some(CONNECT))
            .timeout_global(Some(TIMEOUT))
            .user_agent(concat!("mnem/", env!("CARGO_PKG_VERSION")))
            .build()
            .new_agent();
        let headers = [
            (api::PROGRAM, program.to_owned()),
            (api::AGENT, identity.agent.clone()),
            (api::PROJECT, identity.project.clone()),
            (api::SESSION, identity.session.clone()),
            (
                "authorization",
                token
                    .map(|token| format!("Bearer {token}"))
                    .unwrap_or_default(),
            ),
        ];
        Self {
            agent,
            bank: format!("{}/v1/banks/{bank}", url.trim_end_matches('/')),
            headers: headers
                .into_iter()
                .filter(|(_, value)| !value.is_empty())
                .collect(),
        }
    }

    pub fn init(&self) -> Result<Answer, Unreachable> {
        let request = self.agent.put(&self.bank);
        answer(self.who(request).send_empty())
    }

    pub fn wake(&self, query: &WakeQuery) -> Result<Answer, Unreachable> {
        let mut pairs = vec![("all", query.all.to_string())];
        pairs.extend(query.part.map(|part| ("part", part.to_string())));
        pairs.extend(query.mark.map(|mark| ("mark", mark.to_string())));
        pairs.extend(query.fit.map(|fit| ("fit", fit.to_string())));
        self.get("wake", &pairs)
    }

    /// Saves memories. Sending the same note again writes nothing more.
    pub fn note(&self, note: &Note) -> Result<Answer, Unreachable> {
        self.post("notes", note)
    }

    pub fn news(&self, since: Option<u64>) -> Result<Answer, Unreachable> {
        let since = since.map(|since| ("since", since.to_string()));
        self.get("news", since.as_slice())
    }

    pub fn next_nap(&self) -> Result<Answer, Unreachable> {
        self.get("nap", &[])
    }

    pub fn nap(&self, block: &str, text: &str) -> Result<Answer, Unreachable> {
        let nap = api::Nap {
            block: block.to_owned(),
            text: text.to_owned(),
        };
        self.post("naps", &nap)
    }

    pub fn zoom(&self, range: &str) -> Result<Answer, Unreachable> {
        self.get("zoom", &[("range", range.to_owned())])
    }

    pub fn recall(&self, search: &Search) -> Result<Answer, Unreachable> {
        self.post("recall", search)
    }

    pub fn forget(&self, block: &str) -> Result<Answer, Unreachable> {
        let forget = api::Forget {
            block: block.to_owned(),
        };
        self.post("forget", &forget)
    }

    /// Shows the knobs, after applying `settings` when there are any.
    pub fn config(&self, settings: &[String]) -> Result<Answer, Unreachable> {
        if settings.is_empty() {
            return self.get("config", &[]);
        }
        let config = api::Config {
            set: settings.to_vec(),
        };
        self.post("config", &config)
    }

    pub fn status(&self) -> Result<Answer, Unreachable> {
        self.get("status", &[])
    }

    pub fn import(&self, rows: &Rows) -> Result<Answer, Unreachable> {
        let request = self
            .agent
            .post(format!("{}/import", self.bank))
            .config()
            .timeout_global(Some(BULK_TIMEOUT))
            .build();
        answer(self.who(request).send_json(rows))
    }

    /// The whole bank, or the server's refusal.
    pub fn export(&self) -> Result<Result<Rows, Answer>, Unreachable> {
        let request = self
            .agent
            .get(format!("{}/rows", self.bank))
            .config()
            .timeout_global(Some(BULK_TIMEOUT))
            .build();
        let mut response = self.who(request).call().map_err(lost)?;
        on_tailnet(&response)?;
        if !response.status().is_success() {
            return answer(Ok(response)).map(Err);
        }
        let body = response.body_mut().with_config().limit(REPLY_BYTES);
        body.read_json().map(Ok).map_err(lost)
    }

    fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Answer, Unreachable> {
        let mut request = self.agent.get(format!("{}/{path}", self.bank));
        for (key, value) in query {
            request = request.query(*key, value);
        }
        answer(self.who(request).call())
    }

    fn post(&self, path: &str, body: &impl Serialize) -> Result<Answer, Unreachable> {
        let request = self.agent.post(format!("{}/{path}", self.bank));
        answer(self.who(request).send_json(body))
    }

    fn who<B>(&self, request: ureq::RequestBuilder<B>) -> ureq::RequestBuilder<B> {
        let headers = self.headers.iter();
        headers.fold(request, |request, (name, value)| {
            request.header(*name, value)
        })
    }
}

fn answer(result: Result<Response<ureq::Body>, ureq::Error>) -> Result<Answer, Unreachable> {
    let mut response = result.map_err(lost)?;
    on_tailnet(&response)?;
    let status = response.status();
    let body = response
        .body_mut()
        .with_config()
        .limit(REPLY_BYTES)
        .read_to_string()
        .map_err(lost)?;
    Ok(Answer {
        ok: status.is_success(),
        status: status.as_u16(),
        body,
    })
}

fn on_tailnet(response: &Response<ureq::Body>) -> Result<(), Unreachable> {
    match response.headers().contains_key(api::OFF_TAILNET) {
        true => Err(Unreachable("this machine is off its tailnet".to_owned())),
        false => Ok(()),
    }
}

fn lost(error: ureq::Error) -> Unreachable {
    Unreachable(error.to_string())
}
