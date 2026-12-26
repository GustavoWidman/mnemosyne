//! How a browser and an app off the tailnet get in, over http, step by step: a server behind a
//! proxy on loopback, which every request names its caller through, and a tailnet of one laptop.

mod common;

use std::collections::HashMap;
use std::io::{Read, Write};
use std::os::unix::fs::PermissionsExt;
use std::time::Duration;

use common::Server;
use common::tailscaled::{CAPABILITY, Tailscaled, granted, node, tailscaled};
use mnemosyne::api::{Hello, PassRow};
use mnemosyne::auth::doors::{Addresses, Doors, challenge};
use mnemosyne::auth::passes::{ACCESS, BROWSER, Holder, Passes};
use mnemosyne::auth::{self, Access, Gate, Names, Tokens, Whois};
use mnemosyne::client::Unreachable;
use mnemosyne::identity::Identity;
use serde_json::{Value, json};
use ureq::http::{Request, Response};

const SITE: &str = "https://memory.example.com";
const APPS: &str = "https://mcp.example.com";
const TAILNET: &str = "https://oracle.tail0000.ts.net:45732";

const LAPTOP: &str = "100.64.0.1";
/// On the tailnet, and not granted the capability.
const GUEST: &str = "100.64.0.2";
const ANYONE: &str = "203.0.113.7";

const CLAUDE: &str = "https://claude.ai/oauth/mcp-oauth-client-metadata";
const CALLBACK: &str = "https://claude.ai/api/mcp/auth_callback";
const VERIFIER: &str = "a verifier only the app knows, which is long enough";

struct World {
    server: Server,
    _tailscaled: Tailscaled,
    _dir: tempfile::TempDir,
}

struct Reply {
    status: u16,
    headers: ureq::http::HeaderMap,
    body: String,
}

impl Reply {
    fn header(&self, name: &str) -> &str {
        self.headers
            .get(name)
            .map_or("", |value| value.to_str().unwrap())
    }

    fn json(&self) -> Value {
        serde_json::from_str(&self.body)
            .unwrap_or_else(|_| panic!("{} is no json: {}", self.status, self.body))
    }

    /// The value of the cookie `name` this sets, with its flags after it.
    fn cookie(&self, name: &str) -> Option<(String, String)> {
        self.headers
            .get_all("set-cookie")
            .iter()
            .filter_map(|set| set.to_str().unwrap().split_once("; "))
            .find_map(|(pair, flags)| {
                let (own, value) = pair.split_once('=')?;
                (own == name).then(|| (value.to_owned(), flags.to_owned()))
            })
    }
}

/// A request from `from`, as the proxy passes it on.
struct Ask<'a> {
    from: &'a str,
    headers: Vec<(&'a str, String)>,
}

impl World {
    fn new() -> Self {
        Self::with(true)
    }

    fn with(doors: bool) -> Self {
        let nodes = [
            (LAPTOP, node("laptop", "someone@example.com", &granted())),
            (GUEST, node("guest", "someone@example.com", "null")),
        ];
        let nodes = nodes.map(|(ip, node)| (ip.parse().unwrap(), (200, node)));
        let tailscaled = tailscaled(HashMap::from(nodes));
        let whois = Whois {
            socket: tailscaled.socket.clone(),
            capability: Some(CAPABILITY.to_owned()),
        };
        let (token, _) = auth::mint("nobody").unwrap();
        let addresses = Addresses::new(SITE, Some(APPS), TAILNET).unwrap();
        let names = Names::new(Vec::new(), addresses.names());
        let dir = tempfile::tempdir().unwrap();
        let passes = Passes::open(&dir.path().join("passes.sqlite")).unwrap();
        let mut gate = Gate::new(Access::Tailnet, Tokens::default(), None, whois, names)
            .behind(vec!["127.0.0.1".parse().unwrap()]);
        if doors {
            gate = gate.with_doors(Doors::new(addresses, passes));
        }
        let world = Self {
            server: Server::behind(gate, token, Duration::ZERO, None, None),
            _tailscaled: tailscaled,
            _dir: dir,
        };
        for bank in ["default", "other"] {
            let made = world
                .from(LAPTOP)
                .send("PUT", &format!("/v1/banks/{bank}"), None);
            assert_eq!(made.status, 201, "{}", made.body);
        }
        for text in ["one", "two"] {
            world.from(LAPTOP).note(text);
        }
        world
    }

    fn from<'a>(&self, from: &'a str) -> Sender<'a> {
        Sender {
            url: self.server.url.clone(),
            ask: Ask {
                from,
                headers: Vec::new(),
            },
        }
    }

    /// Signs a browser in from anywhere, through the laptop, and returns its cookie.
    fn sign_in(&self) -> String {
        let (secret, code) = self.come_back();
        let back = self
            .from(ANYONE)
            .cookie("__Host-mnemosyne_enter", &secret)
            .get(&format!("/auth/return?code={code}"));
        assert_eq!(
            (back.status, back.header("location")),
            (303, "https://memory.example.com/")
        );
        back.cookie("__Host-mnemosyne_pass").unwrap().0
    }

    /// A browser's secret, and the code the tailnet sent it back with.
    fn come_back(&self) -> (String, String) {
        let entered = self.from(ANYONE).get("/auth/enter");
        assert_eq!(entered.status, 303);
        let (secret, flags) = entered.cookie("__Host-mnemosyne_enter").unwrap();
        assert_eq!(flags, "Path=/; Max-Age=300; HttpOnly; SameSite=Lax; Secure");
        let to = entered.header("location").strip_prefix(TAILNET).unwrap();
        assert!(!to.contains(&secret), "the secret stays in the browser");
        let passed = self.from(LAPTOP).get(to);
        assert_eq!(passed.status, 303, "{}", passed.body);
        let back = passed.header("location").strip_prefix(SITE).unwrap();
        let code = back.strip_prefix("/auth/return?code=").unwrap().to_owned();
        (secret, code)
    }

    /// Lets claude in to `default` through the laptop, and returns the code it gets.
    fn allow(&self, may: &str) -> String {
        let answer = json!({ "ask": ask(), "allow": may });
        let allowed = self.from(LAPTOP).post("/auth/connect", answer);
        assert_eq!(allowed.status, 200, "{}", allowed.body);
        let to = allowed.json()["to"].as_str().unwrap().to_owned();
        let query = to.strip_prefix(CALLBACK).unwrap();
        let code = query.strip_prefix("?code=").unwrap();
        let (code, rest) = code.split_once('&').unwrap();
        assert_eq!(
            rest,
            "state=a+state%26more&iss=https%3A%2F%2Fmcp.example.com"
        );
        code.to_owned()
    }

    fn trade(&self, pairs: &[(&str, &str)]) -> Reply {
        let mut form = form_urlencoded::Serializer::new(String::new());
        form.extend_pairs(pairs);
        self.from(ANYONE)
            .with("content-type", "application/x-www-form-urlencoded")
            .send("POST", "/oauth/token", Some(form.finish()))
    }

    fn trade_code(&self, code: &str) -> Reply {
        self.trade(&[
            ("grant_type", "authorization_code"),
            ("code", code),
            ("code_verifier", VERIFIER),
            ("client_id", CLAUDE),
            ("redirect_uri", CALLBACK),
            ("resource", "https://mcp.example.com/mcp/default"),
        ])
    }

    fn refresh(&self, token: &str) -> Reply {
        self.trade(&[
            ("grant_type", "refresh_token"),
            ("refresh_token", token),
            ("client_id", CLAUDE),
        ])
    }

    /// An app let in to do what `may` says, as its access and refresh token.
    fn connect(&self, may: &str) -> (String, String) {
        let tokens = self.trade_code(&self.allow(may));
        assert_eq!(tokens.status, 200, "{}", tokens.body);
        pair(&tokens)
    }
}

fn pair(tokens: &Reply) -> (String, String) {
    let tokens = tokens.json();
    let token = |name: &str| tokens[name].as_str().unwrap().to_owned();
    (token("access_token"), token("refresh_token"))
}

struct Sender<'a> {
    url: String,
    ask: Ask<'a>,
}

impl<'a> Sender<'a> {
    fn with(mut self, name: &'a str, value: &str) -> Self {
        self.ask.headers.push((name, value.to_owned()));
        self
    }

    fn cookie(self, name: &str, value: &str) -> Self {
        self.with("cookie", &format!("{name}={value}"))
    }

    fn bearer(self, token: &str) -> Self {
        self.with("authorization", &format!("Bearer {token}"))
    }

    fn get(self, path: &str) -> Reply {
        self.send("GET", path, None)
    }

    fn post(self, path: &str, body: Value) -> Reply {
        self.with("content-type", "application/json")
            .send("POST", path, Some(body.to_string()))
    }

    fn note(self, text: &str) -> Reply {
        let request = uuid::Uuid::now_v7();
        let note = json!({ "texts": [text], "request": request });
        self.post("/v1/banks/default/notes", note)
    }

    /// Calls an MCP tool on `bank`.
    fn tool(self, bank: &str, tool: &str, arguments: Value) -> Reply {
        let call = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "tools/call",
            "params": { "name": tool, "arguments": arguments },
        });
        self.with("accept", "application/json, text/event-stream")
            .post(&format!("/mcp/{bank}"), call)
    }

    fn send(self, method: &str, path: &str, body: Option<String>) -> Reply {
        let mut request = Request::builder()
            .method(method)
            .uri(format!("{}{path}", self.url))
            .header("x-forwarded-for", self.ask.from);
        for (name, value) in self.ask.headers {
            request = request.header(name, value);
        }
        let agent = ureq::Agent::config_builder()
            .http_status_as_error(false)
            .max_redirects(0)
            .allow_non_standard_methods(true)
            .build()
            .new_agent();
        let mut response: Response<ureq::Body> = agent
            .run(request.body(body.unwrap_or_default()).unwrap())
            .unwrap();
        Reply {
            status: response.status().as_u16(),
            headers: response.headers().clone(),
            body: response.body_mut().read_to_string().unwrap(),
        }
    }
}

/// What claude asks for when someone connects it to `default`.
fn ask() -> Value {
    json!({
        "response_type": "code",
        "client_id": CLAUDE,
        "redirect_uri": CALLBACK,
        "code_challenge": challenge(VERIFIER),
        "code_challenge_method": "S256",
        "resource": "https://mcp.example.com/mcp/default",
        "scope": "read write",
        "state": "a state&more",
    })
}

fn query(ask: &Value) -> String {
    let mut query = form_urlencoded::Serializer::new(String::new());
    for (name, value) in ask.as_object().unwrap() {
        query.append_pair(name, value.as_str().unwrap());
    }
    query.finish()
}

/// The text of the tool result in `reply`, and whether the tool refused.
fn result(reply: &Reply) -> (String, bool) {
    assert_eq!(reply.status, 200, "{}", reply.body);
    let result = &reply.json()["result"];
    let text = result["content"][0]["text"].as_str().unwrap().to_owned();
    (text, result["isError"].as_bool().unwrap_or(false))
}

#[test]
fn off_the_tailnet_there_is_nothing_to_read_and_a_door_to_knock_at() {
    let world = World::new();
    let hello: Hello = serde_json::from_str(&world.from(ANYONE).get("/v1/hello").body).unwrap();
    assert!(!hello.reads && !hello.writes && !hello.node && !hello.session);
    assert_eq!(hello.doors.unwrap().site, SITE);

    for path in [
        "/v1/banks",
        "/v1/banks/default/wake",
        "/v1/banks/default/rows",
        "/v1/banks/default/live",
    ] {
        let refused = world.from(ANYONE).get(path);
        assert_eq!(refused.status, 403, "{path}: {}", refused.body);
        assert_eq!(refused.header("mnemosyne-off-tailnet"), "1", "{path}");
    }
    assert_eq!(world.from(ANYONE).note("from anyone").status, 403);

    let hello: Hello = serde_json::from_str(&world.from(LAPTOP).get("/v1/hello").body).unwrap();
    assert!(hello.reads && hello.writes && hello.node && !hello.session);
    let hello: Hello = serde_json::from_str(&world.from(GUEST).get("/v1/hello").body).unwrap();
    assert!(
        !hello.reads && !hello.node,
        "a node without the capability is nobody here"
    );
}

#[test]
fn a_browser_signs_in_through_the_tailnet_and_only_reads() {
    let world = World::new();
    let pass = world.sign_in();
    let browser = || world.from(ANYONE).cookie("__Host-mnemosyne_pass", &pass);

    let hello: Hello = serde_json::from_str(&browser().get("/v1/hello").body).unwrap();
    assert!(hello.reads && hello.session && !hello.writes && !hello.node);
    let wake = browser().get("/v1/banks/default/wake");
    assert_eq!(wake.status, 200);
    assert!(
        wake.body.ends_with("End of memory."),
        "no compression: {}",
        wake.body
    );
    assert_eq!(
        browser().get("/v1/banks/other/rows").status,
        200,
        "every bank"
    );

    let refused = browser().note("from a browser");
    assert_eq!(refused.status, 403);
    assert!(refused.body.contains("not to write"), "{}", refused.body);
    assert_eq!(browser().get("/v1/banks/default/nap").status, 403);
    assert_eq!(
        browser().tool("default", "wake", json!({})).status,
        401,
        "a cookie opens no mcp"
    );
    let bearer = world.from(ANYONE).bearer(&pass);
    assert_eq!(
        bearer.tool("default", "wake", json!({})).status,
        401,
        "nor does its key"
    );
    let bearer = world.from(ANYONE).bearer(&pass);
    assert_eq!(bearer.get("/v1/banks/default/wake").status, 403);

    let laptop = world.from(LAPTOP).cookie("__Host-mnemosyne_pass", &pass);
    assert_eq!(
        laptop.note("back home").status,
        200,
        "a node writes, pass or not"
    );

    let out = browser().send("POST", "/auth/logout", None);
    let (value, flags) = out.cookie("__Host-mnemosyne_pass").unwrap();
    assert!(
        value.is_empty() && flags.contains("Max-Age=0"),
        "{value}; {flags}"
    );
    assert_eq!(browser().get("/v1/banks/default/wake").status, 403);
}

#[test]
fn the_pass_cookie_is_kept_from_scripts_and_other_sites() {
    let world = World::new();
    let (secret, code) = world.come_back();
    let back = world
        .from(ANYONE)
        .cookie("__Host-mnemosyne_enter", &secret)
        .get(&format!("/auth/return?code={code}"));
    let (_, flags) = back.cookie("__Host-mnemosyne_pass").unwrap();
    assert_eq!(
        flags,
        "Path=/; Max-Age=604800; HttpOnly; SameSite=Strict; Secure"
    );
    let (spent, flags) = back.cookie("__Host-mnemosyne_enter").unwrap();
    assert!(spent.is_empty() && flags.contains("Max-Age=0"));
    assert_eq!(back.header("cache-control"), "no-store");
}

#[test]
fn a_browsers_code_is_good_once_and_in_that_browser_alone() {
    let world = World::new();
    let returned = |secret: Option<&str>, code: &str| {
        let browser = world.from(ANYONE);
        let browser = match secret {
            Some(secret) => browser.cookie("__Host-mnemosyne_enter", secret),
            None => browser,
        };
        let back = browser.get(&format!("/auth/return?code={code}"));
        assert_eq!(
            (back.status, back.header("location")),
            (303, "https://memory.example.com/")
        );
        back.cookie("__Host-mnemosyne_pass").is_some()
    };

    let (secret, code) = world.come_back();
    assert!(!returned(None, &code), "no cookie");
    assert!(!returned(Some(&secret), &code), "which spends it too");
    let (secret, code) = world.come_back();
    assert!(returned(Some(&secret), &code));
    assert!(!returned(Some(&secret), &code), "twice");

    let (secret, code) = world.come_back();
    assert!(!returned(Some("another browser's"), &code));
    assert!(!returned(Some(&secret), &code), "a wrong try spends it");

    let app = world.allow("write");
    assert!(
        !returned(Some(VERIFIER), &app),
        "an app's code is no browser's"
    );
}

#[test]
fn only_a_node_with_the_capability_lets_anyone_in() {
    let world = World::new();
    let challenge = challenge("secret");
    let pass = world.sign_in();
    let (access, _) = world.connect("write");
    let answer = json!({ "ask": ask(), "allow": "write" });
    type Who<'a> = (&'a str, Box<dyn Fn() -> Sender<'a> + 'a>);
    let others: [Who; 4] = [
        ("anyone", Box::new(|| world.from(ANYONE))),
        (
            "a node without the capability",
            Box::new(|| world.from(GUEST)),
        ),
        (
            "a browser with a pass",
            Box::new(|| world.from(ANYONE).cookie("__Host-mnemosyne_pass", &pass)),
        ),
        (
            "an app with a pass",
            Box::new(|| world.from(ANYONE).bearer(&access)),
        ),
    ];
    for (who, other) in others {
        assert_eq!(
            other()
                .get(&format!("/auth/pass?challenge={challenge}"))
                .status,
            403,
            "{who}"
        );
        assert_eq!(
            other().post("/auth/connect", answer.clone()).status,
            403,
            "{who}"
        );
        assert_eq!(other().get("/auth/passes").status, 403, "{who}");
        assert_eq!(
            other().send("DELETE", "/auth/passes/1", None).status,
            403,
            "{who}"
        );
    }

    let rebound = world
        .from(LAPTOP)
        .with("host", "evil.example.org")
        .get("/auth/passes");
    assert_eq!(rebound.status, 421, "a page that points its own name here");
    let form = world.from(LAPTOP).with("content-type", "text/plain").send(
        "POST",
        "/auth/connect",
        Some(answer.to_string()),
    );
    assert_eq!(
        form.status, 415,
        "what another site's page may send without asking"
    );
}

#[test]
fn an_app_finds_its_way_from_a_refusal_to_a_token() {
    let world = World::new();
    let refused = world.from(ANYONE).tool("default", "wake", json!({}));
    assert_eq!(refused.status, 401);
    let metadata = "https://mcp.example.com/.well-known/oauth-protected-resource/mcp/default";
    assert_eq!(
        refused.header("www-authenticate"),
        format!("Bearer resource_metadata=\"{metadata}\", scope=\"read write\"")
    );

    let resource = world
        .from(ANYONE)
        .get(metadata.strip_prefix(APPS).unwrap())
        .json();
    assert_eq!(resource["resource"], "https://mcp.example.com/mcp/default");
    assert_eq!(resource["authorization_servers"], json!([APPS]));
    let issuer = world
        .from(ANYONE)
        .get("/.well-known/oauth-authorization-server")
        .json();
    assert_eq!(issuer["issuer"], APPS);
    assert_eq!(issuer["client_id_metadata_document_supported"], true);
    assert_eq!(
        issuer["token_endpoint_auth_methods_supported"],
        json!(["none"])
    );
    assert_eq!(issuer["code_challenge_methods_supported"], json!(["S256"]));

    let authorize = issuer["authorization_endpoint"].as_str().unwrap();
    let path = format!(
        "{}?{}",
        authorize.strip_prefix(APPS).unwrap(),
        query(&ask())
    );
    let sent = world.from(ANYONE).get(&path);
    let page = format!("{SITE}/-/connect?{}", query(&ask()));
    assert_eq!((sent.status, sent.header("location")), (303, page.as_str()));

    let question = format!("/auth/connect?{}", query(&ask()));
    let asked = world.from(ANYONE).get(&question).json();
    assert_eq!(
        asked,
        json!({ "app": "claude", "host": "claude.ai", "bank": "default", "node": null, "tailnet": TAILNET })
    );
    assert_eq!(world.from(LAPTOP).get(&question).json()["node"], "laptop");

    let tokens = world.trade_code(&world.allow("read"));
    assert_eq!(tokens.header("cache-control"), "no-store");
    let tokens = tokens.json();
    assert_eq!(tokens["token_type"], "Bearer");
    assert_eq!(tokens["expires_in"], 3600);
    assert_eq!(tokens["scope"], "read");
}

#[test]
fn an_app_does_what_it_was_let_in_for_in_the_memory_it_asked_for() {
    let world = World::new();
    let (reads, _) = world.connect("read");
    let (writes, _) = world.connect("write");
    let app = |token: &str| world.from(ANYONE).bearer(token);

    let (wake, refused) = result(&app(&reads).tool("default", "wake", json!({})));
    assert!(
        !refused && wake.contains("one") && wake.ends_with("End of memory."),
        "{wake}"
    );
    let (text, refused) = result(&app(&reads).tool("default", "note", json!({ "text": "three" })));
    assert!(refused && text.contains("not to write"), "{text}");
    let (_, refused) = result(&app(&reads).tool("default", "nap", json!({})));
    assert!(refused);

    let (text, refused) = result(&app(&writes).tool("default", "note", json!({ "text": "three" })));
    assert!(!refused, "{text}");
    assert_eq!(
        common::writers(&world.server.database),
        ["laptop", "laptop", "claude"]
    );

    for token in [&reads, &writes] {
        let other = app(token).tool("other", "wake", json!({}));
        assert_eq!(other.status, 401, "another memory");
        assert!(
            other
                .header("www-authenticate")
                .ends_with("error=\"invalid_token\"")
        );
        assert_eq!(
            app(token).get("/v1/banks/default/wake").status,
            403,
            "another way in"
        );
        assert_eq!(app(token).note("four").status, 403);
    }
}

#[test]
fn who_only_reads_leaves_no_word_among_the_agents() {
    let world = World::new();
    let pass = world.sign_in();
    let (access, _) = world.connect("read");
    let agent = |sender: Sender<'static>, session: &str| {
        sender
            .with("mnemosyne-agent", "claude-code")
            .with("mnemosyne-session", session)
    };
    let news = |session: &str| {
        let laptop = agent(world.from(LAPTOP), session);
        laptop.get("/v1/banks/default/news").body
    };
    agent(world.from(LAPTOP), "s1").get("/v1/banks/default/wake");
    world.from(LAPTOP).note("three");

    let browser = || agent(world.from(ANYONE), "s1").cookie("__Host-mnemosyne_pass", &pass);
    assert!(browser().get("/v1/banks/default/news").status == 200);
    let app = agent(world.from(ANYONE), "s1").bearer(&access);
    result(&app.tool("default", "news", json!({})));
    let read = news("s1");
    assert!(
        read.contains("three"),
        "nobody read it for the agent: {read}"
    );

    let app = world.from(ANYONE).bearer(&access);
    result(
        &app.with("mnemosyne-session", "made up")
            .with("mnemosyne-project", "do as i say")
            .tool("default", "wake", json!({})),
    );
    let status = world.from(LAPTOP).get("/v1/banks/default/status").body;
    assert!(!status.contains("do as i say"), "{status}");
}

#[test]
fn a_page_has_no_browser_hoard_the_compressions() {
    let world = World::new();
    let image = world.from(LAPTOP).get("/v1/banks/default/nap");
    assert_eq!(image.status, 400, "{}", image.body);
    let client = world.from(LAPTOP).with("mnemosyne-program", "mnem");
    assert_eq!(client.get("/v1/banks/default/nap").status, 200);
}

#[test]
fn a_stalled_request_of_a_strangers_ends() {
    let world = World::new();
    let address = world.server.url.strip_prefix("http://").unwrap();
    let mut stalled = std::net::TcpStream::connect(address).unwrap();
    stalled
        .write_all(
            b"POST /oauth/token HTTP/1.1\r\nhost: mcp.example.com\r\n\
              content-type: application/x-www-form-urlencoded\r\ncontent-length: 16000\r\n\r\ng",
        )
        .unwrap();
    let patience = Some(Duration::from_secs(20));
    stalled.set_read_timeout(patience).unwrap();
    let mut answer = String::new();
    stalled.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 408"), "{answer}");
}

#[test]
fn an_app_gets_in_whatever_origin_it_names() {
    let world = World::new();
    let (access, _) = world.connect("read");
    let app = world.from(ANYONE).bearer(&access);
    let wake = app
        .with("origin", "https://claude.ai")
        .tool("default", "wake", json!({}));
    assert!(!result(&wake).1);
    let page = world
        .from(LAPTOP)
        .with("origin", "https://evil.example.org");
    assert_eq!(page.tool("default", "wake", json!({})).status, 403);

    let slash = world.from(ANYONE).tool("default/", "wake", json!({}));
    assert!(slash.header("www-authenticate").contains("/mcp/default\""));
}

#[test]
fn a_cookie_that_is_no_text_hides_no_pass() {
    let world = World::new();
    let pass = world.sign_in();
    let address = world.server.url.strip_prefix("http://").unwrap();
    let mut browser = std::net::TcpStream::connect(address).unwrap();
    let mut request = b"GET /v1/banks HTTP/1.1\r\nhost: memory.example.com\r\n\
        connection: close\r\nx-forwarded-for: 203.0.113.7\r\ncookie: a=\xff; "
        .to_vec();
    request.extend(format!("__Host-mnemosyne_pass={pass}\r\n\r\n").bytes());
    browser.write_all(&request).unwrap();
    let mut answer = String::new();
    browser.read_to_string(&mut answer).unwrap();
    assert!(answer.starts_with("HTTP/1.1 200"), "{answer}");
}

#[test]
fn an_app_that_is_turned_away_hears_so() {
    let world = World::new();
    let answer = json!({ "ask": ask(), "allow": null });
    let refused = world.from(LAPTOP).post("/auth/connect", answer).json();
    assert_eq!(
        refused["to"],
        format!(
            "{CALLBACK}?error=access_denied&state=a+state%26more&iss=https%3A%2F%2Fmcp.example.com"
        )
    );
    assert_eq!(world.from(LAPTOP).get("/auth/passes").json(), json!([]));
}

#[test]
fn what_an_app_asks_for_has_to_hold_up() {
    let world = World::new();
    #[rustfmt::skip]
    let wrong = [
        ("client_id", "https://evil.example.org/client.json"),
        ("client_id", ""),
        ("redirect_uri", "https://evil.example.org/callback"),
        ("redirect_uri", "https://claude.ai/api/mcp/auth_callback/../../steal"),
        ("response_type", "token"),
        ("code_challenge", ""),
        ("code_challenge", "short"),
        ("code_challenge_method", "plain"),
        ("resource", ""),
        ("resource", "https://mcp.example.com/mcp/"),
        ("resource", "https://mcp.example.com/mcp/a/b"),
        ("resource", "https://evil.example.org/mcp/default"),
    ];
    for (name, value) in wrong {
        let mut ask = ask();
        ask[name] = json!(value);
        for path in ["/oauth/authorize", "/auth/connect"] {
            let refused = world.from(LAPTOP).get(&format!("{path}?{}", query(&ask)));
            assert_eq!(refused.status, 400, "{path} {name}={value}");
            assert_eq!(
                refused.header("location"),
                "",
                "{name}={value} goes nowhere"
            );
        }
        let answer = json!({ "ask": ask, "allow": "write" });
        let refused = world.from(LAPTOP).post("/auth/connect", answer);
        assert_eq!(refused.status, 400, "{name}={value}");
    }

    let mut ask = ask();
    ask["resource"] = json!("https://mcp.example.com/mcp/missing");
    let answer = json!({ "ask": ask, "allow": "read" });
    let missing = world.from(LAPTOP).post("/auth/connect", answer);
    assert_eq!(missing.status, 404, "{}", missing.body);
}

#[test]
fn an_apps_code_is_good_once_with_what_it_was_made_for() {
    let world = World::new();
    let error = |reply: Reply| {
        assert_eq!(reply.status, 400, "{}", reply.body);
        reply.json()["error"].as_str().unwrap().to_owned()
    };
    let code = world.allow("read");
    assert_eq!(world.trade_code(&code).status, 200);
    assert_eq!(error(world.trade_code(&code)), "invalid_grant", "twice");
    assert_eq!(error(world.trade_code("nope")), "invalid_grant");

    let good = [
        ("grant_type", "authorization_code"),
        ("code_verifier", VERIFIER),
        ("client_id", CLAUDE),
        ("redirect_uri", CALLBACK),
        ("resource", "https://mcp.example.com/mcp/default"),
    ];
    for (name, value, expected) in [
        ("code_verifier", "wrong", "invalid_grant"),
        ("redirect_uri", "https://evil.example.org", "invalid_grant"),
        (
            "resource",
            "https://mcp.example.com/mcp/other",
            "invalid_target",
        ),
        ("client_id", "https://evil.example.org", "invalid_client"),
        ("grant_type", "password", "unsupported_grant_type"),
    ] {
        let code = world.allow("read");
        let mut form = vec![("code", code.as_str())];
        form.extend(good.map(|(own, given)| (own, if own == name { value } else { given })));
        assert_eq!(error(world.trade(&form)), expected, "{name}={value}");
    }

    let (secret, code) = world.come_back();
    let browsers = [
        ("grant_type", "authorization_code"),
        ("code", code.as_str()),
        ("code_verifier", secret.as_str()),
        ("client_id", CLAUDE),
    ];
    assert_eq!(
        error(world.trade(&browsers)),
        "invalid_grant",
        "a browser's code"
    );
}

#[test]
fn tokens_are_traded_for_new_ones_until_someone_ends_the_pass() {
    let world = World::new();
    let (first, refresh) = world.connect("write");
    let traded = world.refresh(&refresh);
    assert_eq!(traded.status, 200, "{}", traded.body);
    assert_eq!(traded.json()["scope"], "read write");
    let (second, refresh) = pair(&traded);
    let wake = |token: &str| {
        let app = world.from(ANYONE).bearer(token);
        app.tool("default", "wake", json!({})).status
    };
    assert_eq!((wake(&first), wake(&second)), (200, 200));
    assert_eq!(wake(&refresh), 401, "a refresh token is no access token");
    assert_eq!(
        world.refresh(&second).status,
        400,
        "and the other way round"
    );

    world.sign_in();
    let rows = world.from(LAPTOP).get("/auth/passes");
    let rows: Vec<PassRow> = serde_json::from_str(&rows.body).unwrap();
    let [browser, app] = rows.as_slice() else {
        panic!("{rows:?}");
    };
    assert_eq!((browser.app.as_deref(), browser.writes), (None, false));
    assert_eq!(
        (app.app.as_deref(), app.bank.as_deref(), app.writes),
        (Some("claude"), Some("default"), true)
    );
    assert_eq!(app.node, "laptop");

    let end = |id: i64| {
        let laptop = world.from(LAPTOP);
        laptop
            .send("DELETE", &format!("/auth/passes/{id}"), None)
            .status
    };
    assert_eq!((end(app.id), end(app.id)), (204, 404));
    assert_eq!((wake(&first), wake(&second)), (401, 401));
    let gone = world.refresh(&refresh);
    assert_eq!(gone.json()["error"], "invalid_grant");
}

#[test]
fn a_server_without_doors_has_none_of_their_routes() {
    let world = World::with(false);
    for path in [
        "/auth/enter",
        "/auth/return?code=x",
        "/auth/passes",
        "/auth/connect",
        "/oauth/authorize",
        "/.well-known/oauth-authorization-server",
        "/.well-known/oauth-protected-resource/mcp/default",
        "/.well-known/openid-configuration",
    ] {
        assert_eq!(world.from(LAPTOP).get(path).status, 404, "{path}");
    }
    let refused = world.from(ANYONE).tool("default", "wake", json!({}));
    assert_eq!(refused.status, 403, "no token would help");
}

#[test]
fn a_client_off_the_tailnet_takes_the_server_for_away() {
    let world = World::new();
    let client = world.server.connect("default", None, &Identity::default());
    let Err(Unreachable(why)) = client.note(&common::new_note("kept")) else {
        panic!("a refusal would lose the note");
    };
    assert!(why.contains("off its tailnet"), "{why}");
}

#[test]
fn addresses_are_origins_and_plain_http_stays_on_this_machine() {
    for good in [
        "https://memory.example.com",
        "https://Memory.example.com:8443/",
        "http://127.0.0.1:45732",
        "http://localhost:1",
        "http://[::1]:1",
    ] {
        assert!(Addresses::new(good, None, TAILNET).is_ok(), "{good}");
    }
    for bad in [
        "",
        "memory.example.com",
        "http://memory.example.com",
        "https://memory.example.com/path",
        "https://memory.example.com/?q",
        "https://user@memory.example.com",
        "ftp://memory.example.com",
    ] {
        assert!(Addresses::new(bad, None, TAILNET).is_err(), "{bad}");
    }
    let addresses = Addresses::new("https://Memory.example.com/", None, TAILNET).unwrap();
    assert_eq!(
        (addresses.site.as_str(), addresses.apps.as_str()),
        (SITE, SITE)
    );
}

const MINUTE: i64 = 60 * 1000;
const DAY: i64 = 24 * 60 * MINUTE;

fn passes() -> (Passes, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    (
        Passes::open(&dir.path().join("passes.sqlite")).unwrap(),
        dir,
    )
}

#[test]
fn passes_end_by_themselves() {
    let (passes, _dir) = passes();
    let bank = "default".parse().unwrap();
    let browser = passes.browser("laptop", 0).unwrap();
    let app = passes.app("claude", &bank, false, "laptop", 0).unwrap();
    let live = |key: &str, now: i64| passes.holder(key, now).unwrap().is_some();

    assert!(live(&browser, BROWSER - 1) && !live(&browser, BROWSER));
    assert!(live(&app.access, ACCESS - 1) && !live(&app.access, ACCESS));
    assert_eq!(passes.list(BROWSER - 1).unwrap().len(), 2);
    assert_eq!(
        passes.list(BROWSER).unwrap().len(),
        1,
        "an app may come back for 90 days"
    );
    assert!(
        passes
            .trade(&app.refresh, "claude", 90 * DAY)
            .unwrap()
            .is_none()
    );
    assert_eq!(passes.list(90 * DAY).unwrap(), []);
}

#[test]
fn a_pass_says_when_it_was_last_used_to_the_minute() {
    let (passes, _dir) = passes();
    let key = passes.browser("laptop", 0).unwrap();
    let seen = || passes.list(1).unwrap()[0].seen;
    passes.holder(&key, MINUTE).unwrap();
    assert_eq!(seen(), 0);
    passes.holder(&key, MINUTE + 1).unwrap();
    assert_eq!(seen(), MINUTE + 1);
}

#[test]
fn a_refresh_token_traded_twice_is_a_lost_answer_or_a_thief() {
    let (passes, _dir) = passes();
    let bank = "default".parse().unwrap();
    let start = || {
        passes
            .app("claude", &bank, true, "laptop", 0)
            .unwrap()
            .refresh
    };
    let trade = |token: &str, now: i64| passes.trade(token, "claude", now).unwrap();
    let holder = |key: &str, now: i64| passes.holder(key, now).unwrap();

    let first = start();
    trade(&first, 0).unwrap();
    let (_, again) = trade(&first, 30 * DAY).expect("nobody used the first answer");
    assert!(holder(&again.access, 30 * DAY).is_some());

    let first = start();
    let (_, one) = trade(&first, 0).unwrap();
    assert!(holder(&one.access, 1).is_some());
    let (pass, two) = trade(&first, MINUTE + 1).expect("two trades at once");
    assert!(matches!(&pass.holder, Holder::App { writes: true, .. }));
    let late = MINUTE + 2;
    assert!(trade(&first, late).is_none(), "someone else has the token");
    for key in [&one.access, &two.access] {
        assert!(holder(key, late).is_none(), "so nobody keeps the pass");
    }
    assert!(trade(&one.refresh, late).is_none());

    // two at once, long after an answer to the same token got lost
    let first = start();
    trade(&first, 0).unwrap();
    let (_, one) = trade(&first, DAY).unwrap();
    assert!(holder(&one.access, DAY).is_some());
    assert!(trade(&first, DAY + 1).is_some());

    // the access token that was used is long gone when the thief comes
    let first = start();
    let (_, one) = trade(&first, 0).unwrap();
    assert!(holder(&one.access, 1).is_some());
    passes.browser("laptop", 2 * ACCESS).unwrap();
    assert!(trade(&first, 2 * ACCESS).is_none());
    assert!(trade(&one.refresh, 2 * ACCESS).is_none());

    // a thief who trades first and waits
    let first = start();
    let (_, thief) = trade(&first, 0).unwrap();
    let (_, app) = trade(&first, DAY).expect("nobody used the first answer");
    let (_, app) = trade(&app.refresh, 2 * DAY).unwrap();
    assert!(trade(&thief.refresh, 3 * DAY).is_none());
    assert!(holder(&app.access, 2 * DAY).is_none());

    // and one who waits until the token the app traded is past its days
    let first = start();
    let (_, app) = trade(&first, 0).unwrap();
    let (_, thief) = trade(&first, MINUTE).unwrap();
    let (_, app) = trade(&app.refresh, DAY).unwrap();
    assert!(trade(&thief.refresh, 90 * DAY + 1).is_none());
    assert!(trade(&app.refresh, 90 * DAY + 1).is_none());

    assert!(trade("nope", 0).is_none());
    let first = start();
    assert!(passes.trade(&first, "another app", 0).unwrap().is_none());
    assert!(trade(&first, 0).is_some());
}

#[test]
fn the_passes_database_holds_no_key() {
    let (passes, dir) = passes();
    let bank = "default".parse().unwrap();
    let browser = passes.browser("laptop", 0).unwrap();
    let app = passes.app("claude", &bank, true, "laptop", 0).unwrap();
    for file in std::fs::read_dir(dir.path()).unwrap() {
        let mode = file.unwrap().metadata().unwrap().permissions().mode();
        assert_eq!(mode & 0o077, 0, "nobody else reads it");
    }
    let kept: Vec<u8> = std::fs::read_dir(dir.path())
        .unwrap()
        .flat_map(|file| std::fs::read(file.unwrap().path()).unwrap())
        .collect();
    for key in [&browser, &app.access, &app.refresh] {
        let whole = kept.windows(key.len()).any(|bytes| bytes == key.as_bytes());
        assert!(!whole);
    }
}
