//! Every access mode against every kind of caller, for a read and a write, through the gate a
//! request passes: a fake tailscaled answers whois on a unix socket as tailscale 1.104 does.

mod common;

use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use argon2::password_hash::PasswordHasher;
use argon2::{Algorithm, Argon2, Params, Version};
use axum::http::{HeaderMap, HeaderValue, header};
use mnemosyne::auth::{self, Access, Gate, Line, Names, Op, Password, Tokens, Whois};

use common::tailscaled::{CAPABILITY, granted, node, tailscaled};

const PASSWORD: &str = "correct horse";

fn cheap_hash(password: &str) -> Password {
    let params = Params::new(8, 1, 1, None).unwrap();
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let hash = argon2.hash_password(password.as_bytes()).unwrap();
    Password::parse(&hash.to_string()).unwrap()
}

fn headers(pairs: &[(&str, &str)]) -> HeaderMap {
    let mut map = HeaderMap::new();
    for (name, value) in pairs {
        map.append(
            header::HeaderName::from_bytes(name.as_bytes()).unwrap(),
            HeaderValue::from_str(value).unwrap(),
        );
    }
    map
}

struct Caller {
    name: &'static str,
    from: &'static str,
    headers: HeaderMap,
}

/// What each mode makes of each caller, for a read and a write: who it is let in as, or the
/// status it is refused with.
#[rustfmt::skip]
const TABLE: &[(&str, [(&str, &str); 4])] = &[
    // caller                       tailnet               tailnet-or-password    password             public
    ("granted node",                [("laptop", "laptop"), ("laptop", "laptop"), ("401", "401"),      ("anyone", "401")]),
    ("node without the capability", [("403", "403"),       ("401", "401"),       ("401", "401"),      ("anyone", "401")]),
    ("tagged node",                 [("lab", "lab"),       ("lab", "lab"),       ("401", "401"),      ("anyone", "401")]),
    ("ipv6 node",                   [("desk", "desk"),     ("desk", "desk"),     ("401", "401"),      ("anyone", "401")]),
    ("whois fails",                 [("403", "403"),       ("401", "401"),       ("401", "401"),      ("anyone", "401")]),
    ("tailnet address of no node",  [("403", "403"),       ("401", "401"),       ("401", "401"),      ("anyone", "401")]),
    ("proxy claiming the tailnet",  [("403", "403"),       ("401", "401"),       ("401", "401"),      ("anyone", "401")]),
    ("token",                       [("403", "403"),       ("ci", "ci"),         ("ci", "ci"),        ("ci", "ci")]),
    ("wrong token",                 [("403", "403"),       ("401", "401"),       ("401", "401"),      ("401", "401")]),
    ("session",                     [("403", "403"),       ("session", "session"), ("session", "session"), ("session", "session")]),
    ("forgotten session",           [("403", "403"),       ("401", "401"),       ("401", "401"),      ("anyone", "401")]),
    ("nothing",                     [("403", "403"),       ("401", "401"),       ("401", "401"),      ("anyone", "401")]),
    ("granted node with a token",   [("laptop", "laptop"), ("ci", "ci"),         ("ci", "ci"),        ("ci", "ci")]),
];

const MODES: [Access; 4] = [
    Access::Tailnet,
    Access::TailnetOrPassword,
    Access::Password,
    Access::Public,
];

#[tokio::test]
async fn every_mode_lets_in_or_refuses_every_kind_of_caller() {
    let ip = |text: &str| text.parse::<IpAddr>().unwrap();
    let tailscaled = tailscaled(HashMap::from([
        (
            ip("100.64.0.1"),
            (200, node("laptop", "someone@example.com", &granted())),
        ),
        (
            ip("100.64.0.2"),
            (200, node("phone", "someone@example.com", "null")),
        ),
        (
            ip("100.64.0.3"),
            (200, node("lab", "tagged-devices", &granted())),
        ),
        (
            ip("fd7a:115c:a1e0::5"),
            (200, node("desk", "someone@example.com", &granted())),
        ),
        (
            ip("100.64.0.4"),
            (500, "tailscaled is having a day".to_owned()),
        ),
    ]));
    let (token, line) = auth::mint("ci").unwrap();
    let bearer = format!("Bearer {token}");

    for (column, access) in MODES.into_iter().enumerate() {
        let whois = Whois {
            socket: tailscaled.socket.clone(),
            capability: Some(CAPABILITY.to_owned()),
        };
        let gate = Arc::new(Gate::new(
            access,
            Tokens::parse(&line).unwrap(),
            Some(cheap_hash(PASSWORD)),
            whois,
            Names::default(),
        ));
        let session = match gate.sign_in(PASSWORD.to_owned()).await {
            Ok(id) => id,
            Err(_) => "0".repeat(64),
        };
        let cookie = format!("{}={session}", auth::COOKIE);
        let stale = format!("{}={}", auth::COOKIE, "f".repeat(64));
        let callers = [
            ("granted node", "100.64.0.1:41641", headers(&[])),
            (
                "node without the capability",
                "100.64.0.2:41641",
                headers(&[]),
            ),
            ("tagged node", "100.64.0.3:41641", headers(&[])),
            ("ipv6 node", "[fd7a:115c:a1e0::5]:41641", headers(&[])),
            ("whois fails", "100.64.0.4:41641", headers(&[])),
            (
                "tailnet address of no node",
                "100.64.0.9:41641",
                headers(&[]),
            ),
            (
                "proxy claiming the tailnet",
                "127.0.0.1:50000",
                headers(&[
                    ("x-forwarded-for", "100.64.0.1"),
                    ("tailscale-user-login", "someone@example.com"),
                    ("tailscale-user-name", "Someone"),
                ]),
            ),
            (
                "token",
                "203.0.113.7:50000",
                headers(&[("authorization", &bearer)]),
            ),
            (
                "wrong token",
                "203.0.113.7:50000",
                headers(&[("authorization", "Bearer nope")]),
            ),
            (
                "session",
                "203.0.113.7:50000",
                headers(&[("cookie", &cookie)]),
            ),
            (
                "forgotten session",
                "203.0.113.7:50000",
                headers(&[("cookie", &stale)]),
            ),
            ("nothing", "203.0.113.7:50000", headers(&[])),
            (
                "granted node with a token",
                "100.64.0.1:41641",
                headers(&[("authorization", &bearer)]),
            ),
        ]
        .map(|(name, from, headers)| Caller {
            name,
            from,
            headers,
        });
        assert_eq!(callers.len(), TABLE.len());

        let asked = tailscaled.asked.load(Ordering::SeqCst);
        for (caller, (name, row)) in callers.iter().zip(TABLE) {
            assert_eq!(caller.name, *name, "the callers follow the table");
            let from: SocketAddr = caller.from.parse().unwrap();
            let (read, write) = row[column];
            for (op, expected) in [(Op::Read, read), (Op::Write, write)] {
                let got = match gate.admit(from, &caller.headers, op).await {
                    Ok(principal) => principal.to_string(),
                    Err(denied) => denied.status().to_string(),
                };
                assert_eq!(got, expected, "{access:?}, {name}, {op:?}");
            }
        }
        let asked = tailscaled.asked.load(Ordering::SeqCst) - asked;
        let tailnet_callers = 2 * callers.iter().filter(|c| is_tailnet(c.from)).count();
        match access.rule().tailnet {
            true => assert_eq!(
                asked, tailnet_callers,
                "{access:?} asks about tailnet addresses only"
            ),
            false => assert_eq!(asked, 0, "{access:?} never asks tailscale"),
        }
    }
}

fn is_tailnet(from: &str) -> bool {
    auth::on_tailnet(from.parse::<SocketAddr>().unwrap().ip())
}

#[tokio::test]
async fn without_a_capability_every_tailnet_node_is_let_in() {
    let ip = |text: &str| text.parse::<IpAddr>().unwrap();
    let tailscaled = tailscaled(HashMap::from([(
        ip("100.64.0.2"),
        (200, node("phone", "someone@example.com", "null")),
    )]));
    let whois = Whois {
        socket: tailscaled.socket.clone(),
        capability: None,
    };
    let gate = Gate::new(
        Access::Tailnet,
        Tokens::default(),
        None,
        whois,
        Names::default(),
    );
    let from: SocketAddr = "100.64.0.2:41641".parse().unwrap();
    let principal = gate.admit(from, &HeaderMap::new(), Op::Write).await;
    assert_eq!(principal.unwrap().to_string(), "phone");
}

#[tokio::test]
async fn a_node_is_let_in_only_by_a_name_that_is_the_servers() {
    let ip: IpAddr = "100.64.0.2".parse().unwrap();
    let phone = (200, node("phone", "someone@example.com", "null"));
    let tailscaled = tailscaled(HashMap::from([(ip, phone)]));
    let whois = Whois {
        socket: tailscaled.socket.clone(),
        capability: None,
    };
    let names = Names::new(
        vec!["Memory.lan".to_owned()],
        vec!["Memory.example.com".to_owned()],
    );
    let gate = Gate::new(Access::Tailnet, Tokens::default(), None, whois, names)
        .behind(vec!["127.0.0.1".parse().unwrap()]);
    let from: SocketAddr = "100.64.0.2:41641".parse().unwrap();
    let https = Line { from, tls: true };
    for own in [
        "100.64.0.9:45732",
        "[fd7a:115c:a1e0::9]:45732",
        "localhost:45732",
        "memory.lan",
    ] {
        let let_in = gate.admit(from, &headers(&[("host", own)]), Op::Read).await;
        assert!(let_in.is_ok(), "{own}");
    }
    for stranger in [
        "evil.example.com:45732",
        "ts.net.example.com",
        "example.com",
        "oracle:45732",
        "",
    ] {
        let headers = headers(&[("host", stranger)]);
        let denied = gate.admit(https, &headers, Op::Read).await.unwrap_err();
        assert_eq!(denied.status(), 421, "{stranger}");
    }

    // a network whose dns lies can answer to a public name, but not over https
    for name in ["oracle.tail1234.ts.net", "memory.example.com"] {
        let named = headers(&[("host", name)]);
        assert!(gate.admit(https, &named, Op::Read).await.is_ok(), "{name}");
        let denied = gate.admit(from, &named, Op::Read).await.unwrap_err();
        assert_eq!(denied, auth::Denied::Plain(name.to_owned()));
    }
    let public = headers(&[("host", "memory.example.com:443")]);
    let proxy: SocketAddr = "127.0.0.1:50000".parse().unwrap();
    for (proto, let_in) in [("https", true), ("http", false)] {
        let mut proxied = public.clone();
        proxied.extend(headers(&[
            ("x-forwarded-for", "100.64.0.2"),
            ("x-forwarded-proto", proto),
        ]));
        let admitted = gate.admit(proxy, &proxied, Op::Read).await;
        assert_eq!(admitted.is_ok(), let_in, "{proto}: {admitted:?}");
    }
}

#[tokio::test]
async fn a_tailscaled_that_is_not_there_puts_everyone_off_the_tailnet() {
    let whois = Whois {
        socket: "/nonexistent/tailscaled.sock".into(),
        capability: None,
    };
    let gate = Gate::new(
        Access::Tailnet,
        Tokens::default(),
        None,
        whois,
        Names::default(),
    );
    let from: SocketAddr = "100.64.0.1:41641".parse().unwrap();
    let denied = gate
        .admit(from, &HeaderMap::new(), Op::Read)
        .await
        .unwrap_err();
    assert_eq!(denied, auth::Denied::OffTailnet);
}

#[test]
fn tailnet_addresses_are_tailscales_ranges_alone() {
    for inside in [
        "100.64.0.0",
        "100.127.255.255",
        "fd7a:115c:a1e0::1",
        "::ffff:100.100.1.1",
    ] {
        assert!(auth::on_tailnet(inside.parse().unwrap()), "{inside}");
    }
    for outside in [
        "100.63.255.255",
        "100.128.0.0",
        "127.0.0.1",
        "fd7a:115c:a1e1::1",
        "::1",
    ] {
        assert!(!auth::on_tailnet(outside.parse().unwrap()), "{outside}");
    }
}

#[test]
fn a_minted_token_is_let_in_by_its_line_alone() {
    let (token, line) = auth::mint("ci").unwrap();
    assert!(!line.contains(&token), "the line keeps only the hash");
    let tokens = Tokens::parse(&format!("# agents\n\n{line}\n")).unwrap();
    assert_eq!(tokens.name(&token), Some("ci"));
    assert_eq!(tokens.name("nope"), None);
    assert!(auth::mint("two words").is_err());
    assert!(Tokens::parse("ci not-a-hash").is_err());
    assert!(Tokens::parse(&format!("{line}\n{}", line.replace("ci ", "cd "))).is_err());
}

#[tokio::test]
async fn a_proxys_caller_is_whoever_it_puts_last() {
    let ip: IpAddr = "100.64.0.1".parse().unwrap();
    let laptop = (200, node("laptop", "someone@example.com", &granted()));
    let tailscaled = tailscaled(HashMap::from([(ip, laptop)]));
    let whois = Whois {
        socket: tailscaled.socket.clone(),
        capability: Some(CAPABILITY.to_owned()),
    };
    let gate = Gate::new(
        Access::Tailnet,
        Tokens::default(),
        None,
        whois,
        Names::default(),
    )
    .behind(vec!["127.0.0.1".parse().unwrap()]);
    let proxy: SocketAddr = "127.0.0.1:50000".parse().unwrap();
    let forwarded = "x-forwarded-for";

    #[rustfmt::skip]
    let cases = [
        ("the node alone",              headers(&[(forwarded, "100.64.0.1")]), true),
        ("the node behind another",     headers(&[(forwarded, "203.0.113.7, 100.64.0.1")]), true),
        ("the node in a second header", headers(&[(forwarded, "203.0.113.7"), (forwarded, "100.64.0.1")]), true),
        ("someone naming the node",     headers(&[(forwarded, "100.64.0.1, 203.0.113.7")]), false),
        ("the same in two headers",     headers(&[(forwarded, "100.64.0.1"), (forwarded, "203.0.113.7")]), false),
        ("no address",                  headers(&[(forwarded, "100.64.0.1, unknown")]), false),
        ("an empty end",                headers(&[(forwarded, "100.64.0.1,")]), false),
        ("nothing said",                headers(&[]), false),
        ("another header",              headers(&[("forwarded", "for=100.64.0.1"), ("x-real-ip", "100.64.0.1")]), false),
    ];
    for (name, headers, let_in) in cases {
        let admitted = gate.admit(proxy, &headers, Op::Write).await;
        assert_eq!(admitted.is_ok(), let_in, "{name}: {admitted:?}");
    }

    let claim = headers(&[(forwarded, "100.64.0.1")]);
    for stranger in ["127.0.0.2:50000", "203.0.113.7:50000", "[::1]:50000"] {
        let from: SocketAddr = stranger.parse().unwrap();
        let denied = gate.admit(from, &claim, Op::Read).await.unwrap_err();
        assert_eq!(denied, auth::Denied::OffTailnet, "{stranger} is no proxy");
    }

    // a proxy that dials the node's own address, and that nobody told the server about
    let node: SocketAddr = "100.64.0.1:50000".parse().unwrap();
    assert!(gate.admit(node, &headers(&[]), Op::Write).await.is_ok());
    let someone = headers(&[(forwarded, "203.0.113.7")]);
    let denied = gate.admit(node, &someone, Op::Read).await.unwrap_err();
    assert_eq!(denied, auth::Denied::OffTailnet);
}
