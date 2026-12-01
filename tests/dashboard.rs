//! The dashboard over http: who sees which page in each access mode, memory text kept as text,
//! forgetting a summary from a page, and paging and filtering the log.

mod common;

use std::time::Duration;

use argon2::password_hash::PasswordHasher;
use argon2::{Algorithm, Argon2, Params, Version};
use common::{Server, ok, prompted};
use mnemosyne::auth::{Access, Password};
use mnemosyne::client::Client;
use regex::Regex;
use uuid::Uuid;

const DAY: &str = "2026-12-01";
const PASSWORD: &str = "correct horse";

/// Every page that reads, for a bank named `bank` whose block 0-1 has a summary.
const PAGES: [&str; 6] = [
    "/dashboard",
    "/dashboard/banks/bank",
    "/dashboard/banks/bank/halves?block=0-3",
    "/dashboard/banks/bank/log",
    "/dashboard/banks/bank/compression",
    "/dashboard/banks/bank/forget?block=0-1",
];

fn password() -> Password {
    let params = Params::new(8, 1, 1, None).unwrap();
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let hash = argon2.hash_password(PASSWORD.as_bytes()).unwrap();
    Password::parse(&hash.to_string()).unwrap()
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        .max_redirects(0)
        .build()
        .new_agent()
}

struct Page {
    status: u16,
    location: Option<String>,
    body: String,
}

/// GETs `path`, carrying each of `headers`.
fn get(server: &Server, path: &str, headers: &[(&str, &str)]) -> Page {
    let mut request = agent().get(format!("{}{path}", server.url));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    page(request.call().unwrap())
}

/// POSTs the form `block=<block>` to forget, carrying each of `headers`.
fn forget(server: &Server, block: &str, headers: &[(&str, &str)]) -> Page {
    let mut request = agent().post(format!("{}/dashboard/banks/bank/forget", server.url));
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let form = request
        .header("content-type", "application/x-www-form-urlencoded")
        .send(format!("block={block}"))
        .unwrap();
    page(form)
}

fn page(mut response: ureq::http::Response<ureq::Body>) -> Page {
    let location = response
        .headers()
        .get("location")
        .map(|value| value.to_str().unwrap().to_owned());
    Page {
        status: response.status().as_u16(),
        location,
        body: response.body_mut().read_to_string().unwrap(),
    }
}

/// Signs in with the password and returns the session cookie, `name=value`.
fn sign_in(server: &Server) -> String {
    let response = agent()
        .post(format!("{}/auth/login", server.url))
        .send_json(serde_json::json!({ "password": PASSWORD }))
        .unwrap();
    assert_eq!(response.status(), 200);
    let set = response.headers()["set-cookie"].to_str().unwrap();
    set.split(';').next().unwrap().to_owned()
}

fn note(client: &Client, text: &str) {
    ok(client.note(text, DAY, Uuid::now_v7()).unwrap());
}

fn compress_all(client: &Client) {
    while let Some(block) = prompted(&ok(client.next_nap().unwrap())) {
        ok(client.nap(&block, &format!("summary of {block}")).unwrap());
    }
}

/// A bank of `n` memories with every summary written.
fn filled(server: &Server, n: usize) -> Client {
    let client = server.client("bank");
    ok(client.init().unwrap());
    for i in 0..n {
        note(&client, &format!("memory {i}"));
    }
    compress_all(&client);
    client
}

/// The ids of the memories a log page lists, in the order it lists them.
fn ids(body: &str) -> Vec<u64> {
    Regex::new(r#"<span class="id">#(\d+)</span>"#)
        .unwrap()
        .captures_iter(body)
        .map(|found| found[1].parse().unwrap())
        .collect()
}

#[test]
fn a_password_server_shows_every_page_to_a_session_and_a_sign_in_form_to_anyone_else() {
    let server = Server::with(Duration::ZERO, Access::Password, Some(password()));
    filled(&server, 4);
    let cookie = sign_in(&server);
    let bearer = format!("Bearer {}", server.token);

    for path in PAGES {
        let signed_in = get(&server, path, &[("cookie", &cookie)]);
        assert_eq!(signed_in.status, 200, "{path}: {}", signed_in.body);
        let with_token = get(&server, path, &[("authorization", &bearer)]);
        assert_eq!(with_token.status, 200, "{path}");

        let anyone = get(&server, path, &[]);
        assert_eq!(anyone.status, 401, "{path}");
        assert!(anyone.body.contains(r#"id="sign-in""#), "{path}");
        assert!(!anyone.body.contains("memory 0"), "{path}");
    }

    let response = agent()
        .get(format!("{}/dashboard/banks/bank", server.url))
        .header("cookie", &cookie)
        .call()
        .unwrap();
    let policy = response.headers()["content-security-policy"]
        .to_str()
        .unwrap();
    assert!(policy.contains("default-src 'none'"), "{policy}");
    assert!(policy.contains("script-src 'self'"), "{policy}");
    assert!(!policy.contains("unsafe-inline"), "{policy}");

    let page = get(&server, "/dashboard", &[("cookie", &cookie)]);
    assert!(page.body.contains("Sign out"), "{}", page.body);
    for asset in [
        "/dashboard/style.css",
        "/dashboard/app.js",
        "/dashboard/icon.svg",
    ] {
        assert_eq!(get(&server, asset, &[]).status, 200, "{asset}");
    }
}

#[test]
fn a_public_dashboard_lets_anyone_read_and_no_one_forget_without_a_credential() {
    let server = Server::with(Duration::ZERO, Access::Public, None);
    let client = filled(&server, 4);
    let origin = server.url.clone();

    for path in PAGES {
        let anyone = get(&server, path, &[]);
        assert_eq!(anyone.status, 200, "{path}: {}", anyone.body);
        let fragment = path.contains("/halves");
        assert!(
            fragment || anyone.body.contains("Reading as anyone"),
            "{path}"
        );
    }
    let halves = get(&server, "/dashboard/banks/bank/halves?block=0-3", &[]);
    assert!(halves.body.contains("summary of 0-1"), "{}", halves.body);
    assert!(
        !halves.body.contains("Forget this summary"),
        "anyone may not forget, so is not offered to"
    );
    let confirm = get(&server, "/dashboard/banks/bank/forget?block=0-1", &[]);
    assert!(!confirm.body.contains("<form"), "{}", confirm.body);

    assert_eq!(forget(&server, "0-1", &[("origin", &origin)]).status, 401);
    assert!(
        ok(client.zoom("0-3").unwrap()).contains("summary of 0-1"),
        "the summary stays"
    );
    let bearer = format!("Bearer {}", server.token);
    let owner = get(
        &server,
        "/dashboard/banks/bank/halves?block=0-3",
        &[("authorization", &bearer)],
    );
    assert!(owner.body.contains("Forget this summary"), "{}", owner.body);
}

#[test]
fn a_tailnet_dashboard_refuses_a_caller_off_the_tailnet() {
    let server = Server::with(Duration::ZERO, Access::Tailnet, None);
    for path in PAGES {
        let page = get(&server, path, &[]);
        assert_eq!(page.status, 403, "{path}");
        assert!(page.body.contains("only its tailnet"), "{path}");
    }
    assert_eq!(
        forget(&server, "0-1", &[("origin", &server.url.clone())]).status,
        403
    );
}

#[test]
fn memory_text_renders_as_text() {
    let server = Server::start(Duration::ZERO);
    let client = server.client("bank");
    ok(client.init().unwrap());
    note(&client, r#"<script>alert("memory")</script> & <b>bold</b>"#);
    note(&client, "<img src=x onerror=alert(1)>");
    compress_all(&client);
    let bearer = format!("Bearer {}", server.token);

    for path in [
        "/dashboard/banks/bank",
        "/dashboard/banks/bank/log",
        "/dashboard/banks/bank/halves?block=0-1",
        "/dashboard/banks/bank/log?pattern=%3Cscript%3E",
    ] {
        let page = get(&server, path, &[("authorization", &bearer)]);
        assert_eq!(page.status, 200, "{path}");
        assert!(
            page.body
                .contains("&lt;script&gt;alert(&quot;memory&quot;)&lt;/script&gt; &amp; &lt;b&gt;"),
            "{path}: {}",
            page.body
        );
        assert!(!page.body.contains("<script>alert"), "{path}");
        assert!(!page.body.contains("<img src=x"), "{path}");
        assert!(!page.body.contains("<b>bold"), "{path}");
    }
    let search = get(
        &server,
        "/dashboard/banks/bank/log?pattern=%22%3E%3Cscript%3E",
        &[("authorization", &bearer)],
    );
    assert!(!search.body.contains(r#""><script>"#), "{}", search.body);
}

#[test]
fn forgetting_from_the_dashboard_drops_the_summary_and_the_next_nap_offers_it_again() {
    let server = Server::with(Duration::ZERO, Access::Password, Some(password()));
    let client = filled(&server, 4);
    let cookie = sign_in(&server);
    let origin = server.url.clone();
    let host = origin.strip_prefix("http://").unwrap().to_owned();

    let confirm = get(
        &server,
        "/dashboard/banks/bank/forget?block=2-3",
        &[("cookie", &cookie)],
    );
    assert!(
        confirm.body.contains("built on it or after it"),
        "{}",
        confirm.body
    );
    assert!(
        confirm.body.contains("Forget 2 summaries"),
        "2-3 and 0-3 go"
    );

    for refused in [
        vec![
            ("cookie", cookie.as_str()),
            ("origin", "https://evil.example"),
        ],
        vec![
            ("cookie", cookie.as_str()),
            ("sec-fetch-site", "cross-site"),
        ],
        vec![("cookie", cookie.as_str())],
    ] {
        assert_eq!(forget(&server, "2-3", &refused).status, 403, "{refused:?}");
    }
    assert!(ok(client.zoom("0-3").unwrap()).contains("summary of 2-3"));
    assert_eq!(forget(&server, "2-3", &[("origin", &origin)]).status, 401);

    let done = forget(&server, "2-3", &[("cookie", &cookie), ("origin", &origin)]);
    assert_eq!(done.status, 303, "{}", done.body);
    let to = done.location.unwrap();
    assert_eq!(to, "/dashboard/banks/bank?forgot=2-3&gone=2");
    let tree = get(&server, &to, &[("cookie", &cookie)]);
    assert!(tree.body.contains("Forgot the summary of"), "{}", tree.body);
    let halves = get(
        &server,
        "/dashboard/banks/bank/halves?block=0-3",
        &[("cookie", &cookie)],
    );
    assert!(halves.body.contains("summary of 0-1"), "{}", halves.body);
    assert!(!halves.body.contains("summary of 2-3"), "{}", halves.body);
    assert!(halves.body.contains("No summary yet"), "{}", halves.body);

    assert_eq!(
        prompted(&ok(client.next_nap().unwrap())).as_deref(),
        Some("2-3")
    );
    compress_all(&client);
    let again = forget(
        &server,
        "0-1",
        &[
            ("cookie", &cookie),
            ("sec-fetch-site", "same-origin"),
            ("host", &host),
        ],
    );
    assert_eq!(again.status, 303);
    let nothing = forget(&server, "0-1", &[("cookie", &cookie), ("origin", &origin)]);
    assert_eq!(nothing.status, 404, "{}", nothing.body);
}

#[test]
fn the_log_pages_newest_first_and_filters_by_pattern_and_source() {
    let server = Server::with(Duration::ZERO, Access::Password, Some(password()));
    let client = server.client("bank");
    ok(client.init().unwrap());
    let cookie = sign_in(&server);
    for i in 0..120 {
        note(&client, &format!("memory {i}"));
    }
    for i in 0..3 {
        let note = serde_json::json!({
            "text": format!("from a browser {i}"), "date": DAY, "request": Uuid::now_v7()
        });
        let sent = agent()
            .post(format!("{}/v1/banks/bank/notes", server.url))
            .header("cookie", &cookie)
            .send_json(note)
            .unwrap();
        assert_eq!(sent.status(), 200);
    }
    let read = |path: &str| {
        let page = get(&server, path, &[("cookie", &cookie)]);
        assert_eq!(page.status, 200, "{path}: {}", page.body);
        page.body
    };

    let first = read("/dashboard/banks/bank/log");
    assert_eq!(ids(&first), (73..=122).rev().collect::<Vec<_>>());
    assert!(first.contains("1–50 of 123 memories"), "{first}");
    assert!(first.contains("page=2"), "{first}");
    let third = read("/dashboard/banks/bank/log?page=3");
    assert_eq!(ids(&third), (0..=22).rev().collect::<Vec<_>>());
    assert!(ids(&read("/dashboard/banks/bank/log?page=9")).is_empty());

    let tens = read("/dashboard/banks/bank/log?pattern=memory%201%5B0-9%5D%24");
    assert_eq!(ids(&tens), (10..=19).rev().collect::<Vec<_>>());
    assert!(tens.contains("of 10 memories that match"), "{tens}");
    let cased = read("/dashboard/banks/bank/log?pattern=MEMORY%2011%24");
    assert_eq!(
        ids(&cased),
        [11],
        "the pattern ignores case, as recall does"
    );
    let by_id = read("/dashboard/banks/bank/log?pattern=%5E%2342%20");
    assert_eq!(
        ids(&by_id),
        [42],
        "it matches the printed line, id included"
    );

    let browser = read("/dashboard/banks/bank/log?source=session");
    assert_eq!(ids(&browser), [122, 121, 120]);
    let tester = read("/dashboard/banks/bank/log?source=tester&pattern=memory%2011");
    assert_eq!(
        ids(&tester),
        [119, 118, 117, 116, 115, 114, 113, 112, 111, 110, 11]
    );
    assert!(
        tester.contains(r#"<option value="session">session (3)</option>"#),
        "{tester}"
    );

    let bad = get(
        &server,
        "/dashboard/banks/bank/log?pattern=%28unclosed",
        &[("cookie", &cookie)],
    );
    assert_eq!(bad.status, 400);
    assert!(bad.body.contains("not a valid regex"), "{}", bad.body);
}

#[test]
fn compression_counts_a_block_out_with_an_agent_apart_from_the_ready_ones() {
    let server = Server::start(Duration::from_secs(600));
    let client = server.client("bank");
    ok(client.init().unwrap());
    for i in 0..6 {
        note(&client, &format!("memory {i}"));
    }
    ok(client.nap("0-1", "summary of 0-1").unwrap());
    let saved = ok(client.nap("2-3", "summary of 2-3").unwrap());
    assert_eq!(prompted(&saved).as_deref(), Some("4-5"), "{saved}");

    let bearer = format!("Bearer {}", server.token);
    let page = get(
        &server,
        "/dashboard/banks/bank/compression",
        &[("authorization", &bearer)],
    );
    assert_eq!(page.status, 200);
    assert!(
        page.body
            .contains("2 blocks wait for a summary: 1 ready now, 1 out with an agent."),
        "{}",
        page.body
    );
}

#[test]
fn a_missing_bank_is_a_page_that_says_so() {
    let server = Server::start(Duration::ZERO);
    let bearer = format!("Bearer {}", server.token);
    for path in [
        "/dashboard/banks/nope",
        "/dashboard/banks/nope/log",
        "/dashboard/banks/no%20such",
    ] {
        let page = get(&server, path, &[("authorization", &bearer)]);
        assert_eq!(page.status, 404, "{path}");
        assert!(page.body.contains("No such bank"), "{path}");
    }
    let root = get(&server, "/", &[]);
    assert_eq!(root.status, 303);
    assert_eq!(root.location.as_deref(), Some("/dashboard"));
}
