//! A blocking client for one bank on a `mnemosyned`.

use std::time::Duration;

use serde::Serialize;
use ureq::Agent;
use ureq::http::Response;
use uuid::Uuid;

use crate::api::{self, BankName, Dump};

const TIMEOUT: Duration = Duration::from_secs(60);
const IMPORT_TIMEOUT: Duration = Duration::from_secs(600);

const NOTE_ATTEMPTS: u32 = 3;

const REPLY_BYTES: u64 = 1 << 30;

/// The server's reply: `ok` for 2xx, and the text either way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer {
    pub ok: bool,
    pub status: u16,
    pub body: String,
}

/// The server did not answer: refused connection, timeout, or a reply cut short.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unreachable(pub String);

pub struct Client {
    agent: Agent,
    bank: String,
    program: String,
    authorization: Option<String>,
}

impl Client {
    /// A client for `bank` on the server at `url`, sending `token` as a bearer token when given.
    pub fn new(url: &str, bank: &BankName, program: &str, token: Option<&str>) -> Self {
        let agent = Agent::config_builder()
            .http_status_as_error(false)
            .timeout_global(Some(TIMEOUT))
            .user_agent(concat!("mnem/", env!("CARGO_PKG_VERSION")))
            .build()
            .new_agent();
        Self {
            agent,
            bank: format!("{}/v1/banks/{bank}", url.trim_end_matches('/')),
            program: program.to_owned(),
            authorization: token.map(|token| format!("Bearer {token}")),
        }
    }

    pub fn init(&self) -> Result<Answer, Unreachable> {
        let request = self.agent.put(&self.bank);
        answer(self.who(request).send_empty())
    }

    pub fn wake(&self, part: Option<usize>, mark: Option<u64>) -> Result<Answer, Unreachable> {
        let mut query = Vec::new();
        if let Some(part) = part {
            query.push(("part", part.to_string()));
        }
        if let Some(mark) = mark {
            query.push(("mark", mark.to_string()));
        }
        self.get("wake", &query)
    }

    /// The whole wake document in one reply, as the memory is now.
    pub fn wake_all(&self) -> Result<Answer, Unreachable> {
        self.get("wake", &[("all", "true".to_owned())])
    }

    /// Saves a memory. With no answer it sends the note again under the same `request`, so the
    /// memory is written once however many attempts reach the server.
    pub fn note(&self, text: &str, date: &str, request: Uuid) -> Result<Answer, Unreachable> {
        let note = api::Note {
            text: text.to_owned(),
            date: date.to_owned(),
            request,
        };
        let mut attempt = 1;
        loop {
            match self.post("notes", &note) {
                Err(_) if attempt < NOTE_ATTEMPTS => {
                    std::thread::sleep(Duration::from_millis(250) * attempt);
                    attempt += 1;
                }
                reply => return reply,
            }
        }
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

    pub fn zoom(&self, block: &str) -> Result<Answer, Unreachable> {
        self.get("zoom", &[("block", block.to_owned())])
    }

    pub fn recall(&self, pattern: &str) -> Result<Answer, Unreachable> {
        self.get("recall", &[("pattern", pattern.to_owned())])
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

    pub fn import(&self, dump: &Dump) -> Result<Answer, Unreachable> {
        let request = self
            .agent
            .post(format!("{}/import", self.bank))
            .config()
            .timeout_global(Some(IMPORT_TIMEOUT))
            .build();
        answer(self.who(request).send_json(dump))
    }

    /// The whole bank, or the server's refusal.
    pub fn export(&self) -> Result<Result<Dump, Answer>, Unreachable> {
        let request = self.agent.get(format!("{}/export", self.bank));
        let mut response = self.who(request).call().map_err(lost)?;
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
        let request = request.header(api::PROGRAM, &self.program);
        match &self.authorization {
            Some(authorization) => request.header("authorization", authorization),
            None => request,
        }
    }
}

fn answer(result: Result<Response<ureq::Body>, ureq::Error>) -> Result<Answer, Unreachable> {
    let mut response = result.map_err(lost)?;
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

fn lost(error: ureq::Error) -> Unreachable {
    Unreachable(error.to_string())
}
