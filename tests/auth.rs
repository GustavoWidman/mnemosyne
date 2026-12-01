//! Access over http: which routes read and which write, signing in and out, wrong passwords,
//! who the store records as the writer, and where `mnem` finds its token.

mod common;

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use argon2::password_hash::PasswordHasher;
use argon2::{Algorithm, Argon2, Params, Version};
use common::{AGENT, Server, ok, prompted};
use mnemosyne::api::Dump;
use mnemosyne::auth::{Access, GUESSES, Password};
use mnemosyne::client::Answer;
use uuid::Uuid;

const DAY: &str = "2026-12-01";
const PASSWORD: &str = "correct horse";

fn password() -> Password {
    let params = Params::new(8, 1, 1, None).unwrap();
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    Password::parse(
        &argon2
            .hash_password(PASSWORD.as_bytes())
            .unwrap()
            .to_string(),
    )
    .unwrap()
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .build()
        .new_agent()
}

fn login(server: &Server, password: &str, https: bool) -> ureq::http::Response<ureq::Body> {
    let mut request = agent().post(format!("{}/auth/login", server.url));
    if https {
        request = request.header("x-forwarded-proto", "https");
    }
    request
        .send_json(serde_json::json!({ "password": password }))
        .unwrap()
}

fn note_with_cookie(server: &Server, cookie: &str) -> u16 {
    let note =
        serde_json::json!({ "text": "from a browser", "date": DAY, "request": Uuid::now_v7() });
    agent()
        .post(format!("{}/v1/banks/bank/notes", server.url))
        .header("cookie", cookie)
        .send_json(note)
        .unwrap()
        .status()
        .as_u16()
}

fn sources(database: &Path) -> Vec<String> {
    let db = rusqlite::Connection::open(database).unwrap();
    let mut rows = db
        .prepare("SELECT source FROM memories ORDER BY id")
        .unwrap();
    rows.query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

fn refused(answer: Answer, status: u16) -> String {
    assert_eq!(answer.status, status, "{}", answer.body);
    answer.body
}

#[test]
fn reads_are_open_and_writes_refused_on_a_public_server() {
    let server = Server::with(Duration::ZERO, Access::Public, None);
    let (owner, anyone) = (server.client("bank"), server.anonymous("bank"));
    ok(owner.init().unwrap());
    for n in 0..2 {
        ok(owner
            .note(&format!("memory {n}"), DAY, Uuid::now_v7())
            .unwrap());
    }

    ok(anyone.wake(None, None).unwrap());
    ok(anyone.zoom("0-1").unwrap());
    ok(anyone.recall("memory").unwrap());
    ok(anyone.config(&[]).unwrap());

    let dump = Dump {
        knobs: Default::default(),
        memories: Vec::new(),
        summaries: Vec::new(),
    };
    for write in [
        anyone.init(),
        anyone.note("anonymous", DAY, Uuid::now_v7()),
        anyone.next_nap(),
        anyone.nap("0-1", "anonymous summary"),
        anyone.forget("0-1"),
        anyone.config(&["wake_lines=8".to_owned()]),
        anyone.import(&dump),
    ] {
        refused(write.unwrap(), 401);
    }
    let export = anyone.export().unwrap().unwrap_err();
    assert_eq!(
        export.status, 401,
        "export hands over everything: {}",
        export.body
    );
}

#[test]
fn a_public_reader_is_never_handed_a_compression() {
    let server = Server::with(Duration::ZERO, Access::Public, None);
    let (owner, anyone) = (server.client("bank"), server.anonymous("bank"));
    ok(owner.init().unwrap());
    ok(owner.note("first", DAY, Uuid::now_v7()).unwrap());
    ok(owner.note("second", DAY, Uuid::now_v7()).unwrap());

    let read = ok(anyone.wake(None, None).unwrap());
    assert!(read.ends_with("End of memory."), "{read}");
    assert_eq!(prompted(&read), None, "{read}");
    let read = ok(owner.wake(None, None).unwrap());
    assert_eq!(prompted(&read).as_deref(), Some("0-1"), "{read}");
}

#[test]
fn a_password_server_lets_in_a_token_and_says_what_to_set_otherwise() {
    let server = Server::start(Duration::ZERO);
    let anyone = server.anonymous("bank");

    let missing = agent()
        .get(format!("{}/v1/banks/bank/wake", server.url))
        .call()
        .unwrap();
    assert_eq!(missing.status(), 401);
    assert_eq!(missing.headers()["www-authenticate"], "Bearer");
    let text = refused(anyone.wake(None, None).unwrap(), 401);
    assert!(text.contains("MNEMOSYNE_TOKEN"), "{text}");

    let wrong =
        mnemosyne::client::Client::new(&server.url, &"bank".parse().unwrap(), "mnem", Some("nope"));
    let text = refused(wrong.init().unwrap(), 401);
    assert!(text.contains("no such token"), "{text}");

    ok(server.client("bank").init().unwrap());
    ok(server
        .client("bank")
        .note("hello", DAY, Uuid::now_v7())
        .unwrap());
    assert_eq!(sources(&server.database), [AGENT]);
}

#[test]
fn signing_in_sets_a_cookie_that_writes_until_signing_out() {
    let server = Server::with(Duration::ZERO, Access::Password, Some(password()));
    ok(server.client("bank").init().unwrap());

    let wrong = login(&server, "battery staple", false);
    assert_eq!(wrong.status(), 401);
    assert!(wrong.headers().get("set-cookie").is_none());

    let plain = login(&server, PASSWORD, false);
    assert_eq!(plain.status(), 200);
    let set = plain.headers()["set-cookie"].to_str().unwrap().to_owned();
    for flag in ["HttpOnly", "SameSite=Strict", "Path=/"] {
        assert!(set.contains(flag), "{set}");
    }
    assert!(
        !set.contains("Secure"),
        "plain http cannot carry a Secure cookie: {set}"
    );
    let https = login(&server, PASSWORD, true);
    let secure = https.headers()["set-cookie"].to_str().unwrap();
    assert!(secure.contains("; Secure"), "{secure}");

    let cookie = set.split(';').next().unwrap().to_owned();
    assert_eq!(note_with_cookie(&server, &cookie), 200);
    ok(server
        .client("bank")
        .note("from an agent", DAY, Uuid::now_v7())
        .unwrap());
    assert_eq!(sources(&server.database), ["session", AGENT]);

    let out = agent()
        .post(format!("{}/auth/logout", server.url))
        .header("cookie", &cookie)
        .send_empty()
        .unwrap();
    assert_eq!(out.status(), 200);
    assert!(
        out.headers()["set-cookie"]
            .to_str()
            .unwrap()
            .contains("Max-Age=0")
    );
    assert_eq!(note_with_cookie(&server, &cookie), 401);
}

#[test]
fn wrong_passwords_run_out_and_then_even_the_right_one_waits() {
    let server = Server::with(Duration::ZERO, Access::Password, Some(password()));
    assert_eq!(
        login(&server, PASSWORD, false).status(),
        200,
        "a right one never counts"
    );
    for _ in 0..GUESSES {
        assert_eq!(login(&server, "guess", false).status(), 401);
    }
    let limited = login(&server, PASSWORD, false);
    assert_eq!(limited.status(), 429);
    let wait: u64 = limited.headers()["retry-after"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert!((1..=60).contains(&wait), "{wait}");
}

#[test]
fn a_tailnet_server_refuses_loopback_and_takes_no_password() {
    let server = Server::with(Duration::ZERO, Access::Tailnet, Some(password()));
    let text = refused(server.client("bank").init().unwrap(), 403);
    assert!(text.contains("only its tailnet"), "{text}");
    assert_eq!(login(&server, PASSWORD, false).status(), 403);
}

fn mnem(server: &Server, home: &Path, env: &[(&str, &str)]) -> (bool, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_mnem"));
    command
        .arg("init")
        .env("MNEMOSYNE_URL", &server.url)
        .env("MNEMOSYNE_BANK", "bank")
        .env("HOME", home)
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("MNEMOSYNE_TOKEN")
        .env_remove("MNEMOSYNE_TOKEN_FILE");
    let out = command.envs(env.iter().copied()).output().unwrap();
    let text = [out.stdout, out.stderr].concat();
    (out.status.success(), String::from_utf8(text).unwrap())
}

#[test]
fn mnem_takes_its_token_from_the_environment_before_the_config_file() {
    let server = Server::start(Duration::ZERO);
    let home = tempfile::tempdir().unwrap();
    let config = home.path().join(".config/mnemosyne");
    std::fs::create_dir_all(&config).unwrap();
    let (right, wrong) = (config.join("right"), config.join("wrong"));
    std::fs::write(&right, format!("{}\n", server.token)).unwrap();
    std::fs::write(&wrong, "nope\n").unwrap();
    let (right, wrong) = (right.to_str().unwrap(), wrong.to_str().unwrap());

    let (ok, text) = mnem(&server, home.path(), &[]);
    assert!(!ok && text.contains("MNEMOSYNE_TOKEN"), "{text}");

    std::fs::write(config.join("config.toml"), "token_file = \"right\"\n").unwrap();
    let (ok, text) = mnem(&server, home.path(), &[]);
    assert!(ok, "token_file, next to the config file: {text}");

    std::fs::write(config.join("config.toml"), "token_file = \"wrong\"\n").unwrap();
    let (ok, text) = mnem(&server, home.path(), &[("MNEMOSYNE_TOKEN_FILE", right)]);
    assert!(ok, "MNEMOSYNE_TOKEN_FILE wins over token_file: {text}");
    let (ok, text) = mnem(
        &server,
        home.path(),
        &[
            ("MNEMOSYNE_TOKEN", &server.token),
            ("MNEMOSYNE_TOKEN_FILE", wrong),
        ],
    );
    assert!(ok, "MNEMOSYNE_TOKEN wins over both: {text}");
    let (ok, text) = mnem(&server, home.path(), &[]);
    assert!(!ok && text.contains("no such token"), "{text}");
}
