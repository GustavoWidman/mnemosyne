mod common;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::process::Command;
use std::time::Duration;

use common::{Server, new_note, note, ok, prompted};
use mnemosyne::api::{Rows, WakeQuery};
use mnemosyne::client::Client;

fn saved_id(reply: &str) -> u64 {
    let id = reply
        .strip_prefix("Saved as #")
        .and_then(|rest| rest.split('.').next())
        .unwrap_or_else(|| panic!("not a saved note: {reply}"));
    id.parse().unwrap()
}

fn compress_all(client: &Client) {
    while let Some(block) = prompted(&ok(client.next_nap().unwrap())) {
        ok(client.nap(&block, &format!("summary of {block}")).unwrap());
    }
}

fn at(part: usize, mark: u64) -> WakeQuery {
    WakeQuery {
        part: Some(part),
        mark: Some(mark),
        ..WakeQuery::default()
    }
}

/// One part of a wake, up to `End of memory.`: at `mark`, or as the memory is now.
fn wake(client: &Client, part: usize, mark: Option<u64>) -> String {
    let query = WakeQuery {
        part: Some(part),
        mark,
        ..WakeQuery::default()
    };
    let text = ok(client.wake(&query).unwrap());
    const END: &str = "End of memory.";
    match text.find(END) {
        Some(end) => text[..end + END.len()].to_owned(),
        None => text,
    }
}

/// The mark the command at the end of a part names.
fn mark(part: &str) -> u64 {
    let command = part.lines().last().unwrap();
    assert!(command.contains("Read on: mnem wake "), "{part}");
    command.rsplit(' ').next().unwrap().parse().unwrap()
}

/// A whole wake document, read the way an agent reads it: part 1 as the memory is now, then
/// every part at the mark part 1 names.
fn read_all(client: &Client) -> Vec<String> {
    let mut parts = vec![wake(client, 1, None)];
    while !parts.last().unwrap().ends_with("End of memory.") {
        let at = mark(&parts[0]);
        parts.push(wake(client, parts.len() + 1, Some(at)));
        assert!(parts.len() < 100, "the document never ends");
    }
    parts
}

fn memory_lines(text: &str) -> Vec<&str> {
    text.lines().filter(|line| line.starts_with('#')).collect()
}

#[test]
fn parallel_notes_get_dense_ids_and_a_retry_writes_nothing() {
    let server = Server::start(Duration::ZERO);
    ok(server.client("shared").init().unwrap());

    let agents: Vec<_> = (0..8)
        .map(|agent| {
            let client = server.client("shared");
            std::thread::spawn(move || {
                (0..125)
                    .map(|n| {
                        let text = format!("agent {agent} note {n}");
                        let note = new_note(&text);
                        let first = client.note(&note).unwrap();
                        let retry = client.note(&note).unwrap();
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
    let dump = server.client("shared").export().unwrap().unwrap();
    let stored: Vec<&str> = dump.memories.iter().map(|m| m.4.as_str()).collect();
    let replied: Vec<&str> = texts.values().map(String::as_str).collect();
    assert_eq!(stored, replied, "memory #i holds the text its reply named");
}

#[test]
fn a_compression_goes_to_one_agent_until_its_lease_runs_out() {
    let lease = Duration::from_millis(300);
    let server = Server::start(lease);
    let (a, b) = (server.client("bank"), server.client("bank"));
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
    let dump = a.export().unwrap().unwrap();
    assert_eq!(dump.summaries[0].4.as_deref(), Some("summary by a"));
}

#[test]
fn every_part_of_a_document_reads_what_its_first_part_read() {
    let server = Server::start(Duration::ZERO);
    let client = server.client("bank");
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

    let before = read_all(&client);
    assert!(before.len() > 2, "{} parts", before.len());
    let at = mark(&before[0]);
    assert_eq!(at, 32 + 15, "the mark counts 32 memories and 15 summaries");
    let summaries = before.concat().matches("summary of").count();
    assert!(summaries > 0, "the document folds the first 16 memories");

    let mut during = vec![wake(&client, 1, None)];
    compress_all(&client);
    for n in 32..40 {
        note(&client, &format!("memory {n}"));
    }
    for part in 2..=before.len() {
        during.push(wake(&client, part, Some(at)));
    }
    assert_eq!(during, before);

    let after = read_all(&client).concat();
    assert!(
        after.matches("summary of").count() > summaries,
        "the next document reads the newer summaries"
    );
}

#[test]
fn wake_reads_a_summary_saved_after_the_newest_memory() {
    let server = Server::start(Duration::ZERO);
    let client = server.client("bank");
    ok(client.init().unwrap());
    ok(client.config(&["wake_lines=2".to_owned()]).unwrap());
    for n in 0..4 {
        note(&client, &format!("memory {n}"));
    }
    for block in ["0-1", "2-3", "0-3"] {
        ok(client.nap(block, &format!("summary of {block}")).unwrap());
    }

    let text = wake(&client, 1, None);
    let halves = ["#0-1 summary of 0-1", "#2-3 summary of 2-3"];
    assert_eq!(memory_lines(&text), halves, "{text}");

    ok(client.config(&["wake_lines=1".to_owned()]).unwrap());
    let text = wake(&client, 1, None);
    assert_eq!(memory_lines(&text), ["#0-3 summary of 0-3"], "{text}");
}

#[test]
fn a_wake_at_a_mark_the_memory_has_not_reached_says_to_start_over() {
    let server = Server::start(Duration::ZERO);
    let client = server.client("bank");
    ok(client.init().unwrap());
    for n in 0..3 {
        note(&client, &format!("memory {n}"));
    }

    let refused = client.wake(&at(2, 4)).unwrap();
    assert_eq!(refused.status, 400, "{}", refused.body);
    assert_eq!(
        refused.body,
        "The memory is at mark 3, so it has no document at mark 4. Start over: mnem wake"
    );
    let at_now = ok(client.wake(&at(1, 3)).unwrap());
    assert_eq!(memory_lines(&at_now).len(), 3);
}

#[test]
fn a_missing_bank_refuses_and_stays_missing_until_init() {
    let server = Server::start(Duration::ZERO);
    let client = server.client("typo");

    let refused = client.note(&new_note("hello")).unwrap();
    assert_eq!(refused.status, 404);
    assert!(refused.body.ends_with("mnem init"), "{}", refused.body);
    assert_eq!(client.wake(&WakeQuery::default()).unwrap().status, 404);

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
    let client = server.client("bank");
    ok(client.init().unwrap());

    let refused = client.note(&new_note(&"x".repeat(281))).unwrap();
    assert_eq!(refused.status, 400);
    assert!(refused.body.contains("280"), "{}", refused.body);

    ok(client.config(&["entry_bytes=100".to_owned()]).unwrap());
    let refused = client.note(&new_note(&"x".repeat(101))).unwrap();
    assert_eq!(refused.status, 400);
    assert!(refused.body.contains("100"), "{}", refused.body);

    let dump = client.export().unwrap().unwrap();
    assert!(dump.memories.is_empty(), "nothing was saved");
}

#[test]
fn a_lower_byte_limit_leaves_saved_text_readable() {
    let server = Server::start(Duration::ZERO);
    let client = server.client("bank");
    ok(client.init().unwrap());
    let long = "x".repeat(200);
    note(&client, &long);
    note(&client, "short");
    ok(client.nap("0-1", &"y".repeat(200)).unwrap());

    ok(client.config(&["entry_bytes=100".to_owned()]).unwrap());
    let wake = ok(client.wake(&WakeQuery::default()).unwrap());
    assert!(wake.contains(&long), "{wake}");
    let dump = client.export().unwrap().unwrap();
    assert_eq!(dump.summaries[0].4, Some("y".repeat(200)));
    assert_eq!(dump.memories[0].4, long);
}

#[test]
fn the_whole_document_reads_in_one_reply_and_ends_like_the_last_part() {
    let server = Server::start(Duration::ZERO);
    let client = server.client("bank");
    ok(client.init().unwrap());
    for n in 0..5 {
        note(&client, &format!("memory {n}"));
    }
    ok(client.config(&["part_lines=2".to_owned()]).unwrap());

    let parts = read_all(&client);
    assert_eq!(parts.len(), 3);
    let all = WakeQuery {
        all: true,
        ..WakeQuery::default()
    };
    let whole = ok(client.wake(&all).unwrap());
    let in_parts: Vec<&str> = parts.iter().flat_map(|part| memory_lines(part)).collect();
    assert_eq!(memory_lines(&whole), in_parts);
    assert!(!whole.contains("Part "), "{whole}");
    assert!(
        whole.contains("\nEnd of memory.\n\nCompress #0-1"),
        "{whole}"
    );

    let both = format!("{}/v1/banks/bank/wake?all=true&part=2", server.url);
    let refused = ureq::get(&both)
        .header("authorization", format!("Bearer {}", server.token))
        .config()
        .http_status_as_error(false)
        .build()
        .call()
        .unwrap();
    assert_eq!(refused.status(), 400);
}

#[test]
fn the_server_does_not_start_in_a_time_zone_it_does_not_know() {
    let dir = tempfile::tempdir().unwrap();
    let done = Command::new(env!("CARGO_BIN_EXE_mnemosyned"))
        .arg("--database")
        .arg(dir.path().join("memory.sqlite"))
        .env("TZ", "Atlantis/Poseidonis")
        .output()
        .unwrap();
    assert!(!done.status.success());
    let said = String::from_utf8(done.stderr).unwrap();
    assert!(said.contains("TZ=Atlantis/Poseidonis"), "{said}");
}

#[test]
fn a_long_answer_is_packed_and_a_short_one_is_not() {
    let server = Server::start(Duration::ZERO);
    let client = server.client("work");
    ok(client.init().unwrap());
    // ureq unpacks what it gets and says nothing of it
    let packed = |path: &str| {
        let host = server.url.strip_prefix("http://").unwrap();
        let mut stream = TcpStream::connect(host).unwrap();
        write!(
            stream,
            "GET /v1/banks/work/{path} HTTP/1.1\r\nhost: {host}\r\nauthorization: Bearer {}\r\n\
             accept-encoding: gzip\r\nconnection: close\r\n\r\n",
            server.token
        )
        .unwrap();
        let mut answer = Vec::new();
        stream.read_to_end(&mut answer).unwrap();
        let answer = String::from_utf8_lossy(&answer);
        assert!(answer.starts_with("HTTP/1.1 200 "), "{answer}");
        answer.contains("content-encoding: gzip\r\n")
    };
    assert!(!packed("wake"));
    for n in 0..32 {
        note(
            &client,
            &format!("{n}: {}", "a memory of some length. ".repeat(4)),
        );
    }
    assert!(packed("wake"));
    // a memory comes with those around it, and a block as its two halves
    assert!(packed("zoom?range=3"));
    assert!(!packed("zoom?range=0-31"));
    assert!(wake(&client, 1, None).contains("31: a memory of some length."));
}

#[test]
fn a_live_stream_brings_each_memory_and_ends_with_the_server() {
    let server = Server::start(Duration::ZERO);
    let client = server.client("work");
    ok(client.init().unwrap());
    note(&client, "the first");

    let url = format!("{}/v1/banks/work/live?after=0", server.url);
    let response = ureq::get(url)
        .header("authorization", format!("Bearer {}", server.token))
        .call()
        .unwrap();
    let mut lines = BufReader::new(response.into_body().into_reader()).lines();
    let mut next = || {
        let data = lines.find_map(|line| line.unwrap().strip_prefix("data: ").map(str::to_owned));
        data.map(|data| serde_json::from_str::<Rows>(&data).unwrap())
    };
    assert_eq!(next().unwrap().memories[0].4, "the first");
    note(&client, "the second");
    let news = next().unwrap();
    assert_eq!(news.memories.len(), 1);
    assert_eq!(news.memories[0].4, "the second");

    let stopping = std::thread::spawn(move || drop(server));
    assert!(next().is_none());
    stopping.join().unwrap();
}
