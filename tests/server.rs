//! The server's behavior over HTTP, against a real server on a temporary database.

mod common;

use std::collections::BTreeMap;
use std::time::Duration;

use common::{Server, ok, prompted};
use mnemosyne::client::Client;
use uuid::Uuid;

const DAY: &str = "2026-12-01";

/// The id in a `Saved as #<id>.` reply.
fn saved_id(reply: &str) -> u64 {
    let id = reply
        .strip_prefix("Saved as #")
        .and_then(|rest| rest.split('.').next())
        .unwrap_or_else(|| panic!("not a saved note: {reply}"));
    id.parse().unwrap()
}

fn note(client: &Client, text: &str) -> String {
    ok(client.note(text, DAY, Uuid::now_v7()).unwrap())
}

/// Saves every summary the server hands out until none is left.
fn compress_all(client: &Client) {
    while let Some(block) = prompted(&ok(client.next_nap().unwrap())) {
        ok(client.nap(&block, &format!("summary of {block}")).unwrap());
    }
}

/// Part `part` of the wake document as of `t` memories, without the compression prompt that
/// may follow the last part: that one reflects the memory now.
fn wake(client: &Client, part: usize, t: u64) -> String {
    let text = ok(client.wake(Some(part), Some(t)).unwrap());
    const END: &str = "End of memory.";
    match text.find(END) {
        Some(end) => text[..end + END.len()].to_owned(),
        None => text,
    }
}

/// Every part of the wake document as of `t` memories, following each part to the next.
fn read_all(client: &Client, t: u64) -> Vec<String> {
    let mut parts = Vec::new();
    for part in 1.. {
        let text = wake(client, part, t);
        let last = text.ends_with("End of memory.");
        parts.push(text);
        if last {
            return parts;
        }
        assert!(part < 100, "the document never ends");
    }
    unreachable!()
}

#[test]
fn parallel_notes_get_dense_ids_and_a_retry_writes_nothing() {
    let server = Server::start(Duration::ZERO);
    ok(server.client("shared", "setup").init().unwrap());

    let agents: Vec<_> = (0..8)
        .map(|agent| {
            let client = server.client("shared", &format!("agent-{agent}"));
            std::thread::spawn(move || {
                (0..125)
                    .map(|n| {
                        let text = format!("agent {agent} note {n}");
                        let request = Uuid::now_v7();
                        let first = client.note(&text, DAY, request).unwrap();
                        let retry = client.note(&text, DAY, request).unwrap();
                        let id = saved_id(&ok(first));
                        assert_eq!(saved_id(&ok(retry)), id, "the retry of {text}");
                        (id, text)
                    })
                    .collect::<Vec<_>>()
            })
        })
        .collect();

    let mut texts = BTreeMap::new();
    for agent in agents {
        for (id, text) in agent.join().unwrap() {
            assert_eq!(texts.insert(id, text), None, "#{id} was handed out twice");
        }
    }
    assert_eq!(
        texts.keys().copied().collect::<Vec<_>>(),
        (0..1000).collect::<Vec<u64>>()
    );
    let dump = server.client("shared", "reader").export().unwrap().unwrap();
    let stored: Vec<&str> = dump.memories.iter().map(|m| m.text.as_str()).collect();
    let replied: Vec<&str> = texts.values().map(String::as_str).collect();
    assert_eq!(stored, replied, "memory #i holds the text its reply named");
}

#[test]
fn a_compression_goes_to_one_agent_until_its_lease_runs_out() {
    let lease = Duration::from_millis(300);
    let server = Server::start(lease);
    let (a, b) = (server.client("bank", "a"), server.client("bank", "b"));
    ok(a.init().unwrap());

    assert_eq!(prompted(&note(&a, "first")), None);
    assert_eq!(prompted(&note(&b, "second")).as_deref(), Some("0-1"));
    assert_eq!(prompted(&note(&a, "third")), None, "b holds 0-1");
    assert_eq!(prompted(&ok(a.next_nap().unwrap())), None, "b holds 0-1");

    std::thread::sleep(lease + Duration::from_millis(100));
    assert_eq!(prompted(&ok(a.next_nap().unwrap())).as_deref(), Some("0-1"));
    ok(a.nap("0-1", "summary by a").unwrap());

    let late = b.nap("0-1", "summary by b").unwrap();
    assert_eq!(late.status, 400, "{}", late.body);
    let zoom = ok(a.zoom("0-3").unwrap());
    assert_eq!(zoom.lines().next(), Some("#0-1 summary by a"));
}

#[test]
fn every_part_of_a_document_reads_the_summaries_its_first_part_read() {
    let server = Server::start(Duration::ZERO);
    let client = server.client("bank", "reader");
    ok(client.init().unwrap());
    let settings = ["wake_lines=8".to_owned(), "part_lines=3".to_owned()];
    ok(client.config(&settings).unwrap());
    for n in 0..16 {
        note(&client, &format!("memory {n}"));
    }
    compress_all(&client);
    for n in 16..32 {
        note(&client, &format!("memory {n}"));
    }

    let before = read_all(&client, 32);
    assert!(before.len() > 2, "{} parts", before.len());
    let summaries = before.concat().matches("summary of").count();
    assert!(summaries > 0, "the document folds the first 16 memories");

    let mut during = vec![wake(&client, 1, 32)];
    compress_all(&client);
    for part in 2..=before.len() {
        during.push(wake(&client, part, 32));
    }
    assert_eq!(during, before);

    note(&client, "memory 32");
    let after = read_all(&client, 33).concat();
    assert!(
        after.matches("summary of").count() > summaries,
        "a document as of a newer memory reads the newer summaries"
    );
}

#[test]
fn a_missing_bank_refuses_and_stays_missing_until_init() {
    let server = Server::start(Duration::ZERO);
    let client = server.client("typo", "x");

    let refused = client.note("hello", DAY, Uuid::now_v7()).unwrap();
    assert_eq!(refused.status, 404);
    assert!(refused.body.ends_with("mnem init"), "{}", refused.body);
    assert_eq!(client.wake(None, None).unwrap().status, 404);

    assert_eq!(client.init().unwrap().status, 201);
    assert_eq!(
        client.init().unwrap().status,
        200,
        "init again changes nothing"
    );
    assert_eq!(saved_id(&note(&client, "hello")), 0);
}

#[test]
fn an_entry_over_the_byte_limit_refuses_with_the_limit() {
    let server = Server::start(Duration::ZERO);
    let client = server.client("bank", "x");
    ok(client.init().unwrap());

    let refused = client.note(&"x".repeat(281), DAY, Uuid::now_v7()).unwrap();
    assert_eq!(refused.status, 400);
    assert!(refused.body.contains("280"), "{}", refused.body);

    ok(client.config(&["entry_bytes=100".to_owned()]).unwrap());
    let refused = client.note(&"x".repeat(101), DAY, Uuid::now_v7()).unwrap();
    assert_eq!(refused.status, 400);
    assert!(refused.body.contains("100"), "{}", refused.body);

    let dump = client.export().unwrap().unwrap();
    assert!(dump.memories.is_empty(), "nothing was saved");
}
