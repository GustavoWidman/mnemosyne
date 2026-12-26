//! The dashboard's files, and what a page learns before it shows anything.

mod common;

use std::path::Path;

use common::Server;
use mnemosyne::api::Hello;
use mnemosyne::auth::{self, Access, Password};
use ureq::http::{Response, StatusCode};

fn build(dir: &Path) {
    let files = [
        ("index.html", "<title>mnemosyne</title>"),
        ("index.html.etag", "\"page\""),
        ("index.html.br", "brotli"),
        ("index.html.br.etag", "\"page-br\""),
        ("favicon.svg", "<svg/>"),
        ("favicon.svg.etag", "\"icon\""),
        ("_app/immutable/index-abc.js", "let a"),
    ];
    std::fs::create_dir_all(dir.join("_app/immutable")).unwrap();
    for (name, text) in files {
        std::fs::write(dir.join(name), text).unwrap();
    }
}

fn get(server: &Server, path: &str, headers: &[(&str, &str)]) -> Response<ureq::Body> {
    let mut request = ureq::get(format!("{}{path}", server.url));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let config = request.config().http_status_as_error(false).build();
    config.call().unwrap()
}

fn header<'a>(response: &'a Response<ureq::Body>, name: &str) -> Option<&'a str> {
    response.headers().get(name)?.to_str().ok()
}

fn hello(server: &Server, headers: &[(&str, &str)]) -> Hello {
    let mut response = get(server, "/v1/hello", headers);
    response.body_mut().read_json().unwrap()
}

#[test]
fn hashed_files_are_kept_for_a_year_and_the_page_is_checked_by_its_content() {
    let dir = tempfile::tempdir().unwrap();
    build(dir.path());
    let server = Server::with_web(Access::Password, None, dir.path().to_owned());

    let script = get(&server, "/_app/immutable/index-abc.js", &[]);
    assert_eq!(
        header(&script, "cache-control"),
        Some("public, max-age=31536000, immutable")
    );
    let gone = get(&server, "/_app/immutable/index-old.js", &[]);
    assert_eq!(gone.status(), StatusCode::NOT_FOUND);
    assert_eq!(header(&gone, "cache-control"), Some("no-store"));

    let mut page = get(&server, "/", &[]);
    assert_eq!(header(&page, "cache-control"), Some("no-cache"));
    assert_eq!(header(&page, "etag"), Some("\"page\""));
    assert_eq!(header(&page, "last-modified"), None);
    let policy = header(&page, "content-security-policy").unwrap();
    for rule in ["script-src 'self';", "frame-ancestors 'none'"] {
        assert!(policy.contains(rule), "{policy}");
    }
    let text = page.body_mut().read_to_string().unwrap();
    assert_eq!(text, "<title>mnemosyne</title>");

    let same = get(&server, "/", &[("if-none-match", "\"page\"")]);
    assert_eq!(same.status(), StatusCode::NOT_MODIFIED);
    let stale = get(&server, "/", &[("if-none-match", "\"older\"")]);
    assert_eq!(stale.status(), StatusCode::OK);
    let small = get(&server, "/", &[("accept-encoding", "br")]);
    assert_eq!(header(&small, "etag"), Some("\"page-br\""));
    let icon = get(&server, "/favicon.svg", &[]);
    assert_eq!(header(&icon, "etag"), Some("\"icon\""));
}

#[test]
fn a_banks_own_address_gets_the_page_and_an_unknown_route_does_not() {
    let dir = tempfile::tempdir().unwrap();
    build(dir.path());
    let server = Server::with_web(Access::Password, None, dir.path().to_owned());

    let mut bank = get(&server, "/career", &[]);
    let text = bank.body_mut().read_to_string().unwrap();
    assert_eq!(text, "<title>mnemosyne</title>");
    assert_eq!(
        get(&server, "/v1/nothing", &[]).status(),
        StatusCode::NOT_FOUND
    );
    let bare = Server::start(std::time::Duration::ZERO);
    assert_eq!(get(&bare, "/", &[]).status(), StatusCode::NOT_FOUND);
}

#[test]
fn a_page_learns_whether_to_ask_for_a_password() {
    let password = Password::parse(&auth::hash("hunter2").unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    build(dir.path());
    let web = || dir.path().to_owned();
    let server = Server::with_web(Access::Password, Some(password), web());

    let stranger = hello(&server, &[]);
    assert!(!stranger.reads && !stranger.writes && stranger.password);
    assert!(stranger.refusal.is_some());

    let body = r#"{"password": "hunter2"}"#;
    let signed = ureq::post(format!("{}/auth/login", server.url))
        .content_type("application/json")
        .send(body)
        .unwrap();
    let cookie = header(&signed, "set-cookie").unwrap();
    assert!(!cookie.contains("Secure"), "plain http: {cookie}");
    let cookie = cookie.split(';').next().unwrap();
    let owner = hello(&server, &[("cookie", cookie)]);
    assert!(owner.reads && owner.writes && owner.session);
    assert_eq!(owner.refusal, None);

    let bearer = format!("Bearer {}", server.token);
    let agent = hello(&server, &[("authorization", &bearer)]);
    assert!(agent.writes && !agent.session);

    let public = Server::with_web(Access::Public, None, web());
    let anyone = hello(&public, &[]);
    assert!(anyone.reads && !anyone.writes && !anyone.password);
}
