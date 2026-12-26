//! What the store keeps beyond the model: who wrote what and when, and the rows a replica
//! follows.

use mnemosyne::api::{MemoryRow, Rows, SummaryRow};
use mnemosyne::core::{Block, Entry, Gaps, MemoryId, Origin, Snapshot};
use mnemosyne::store::{Bank, Stamp, Store};

struct Fixture {
    store: Store,
    bank: Bank,
    _dir: tempfile::TempDir,
}

fn origin(node: &str, session: &str) -> Origin {
    Origin {
        node: node.to_owned(),
        agent: "claude-code".to_owned(),
        project: "coeus".to_owned(),
        session: session.to_owned(),
    }
}

fn entry(text: &str) -> Entry {
    Entry::stored(text).unwrap()
}

impl Fixture {
    /// A bank of `n` memories, memory `i` written at `1000 + i` by altar or, every other time,
    /// by lab.
    fn new(n: u64) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open(&dir.path().join("memory.sqlite")).unwrap();
        store.create("bank", 500).unwrap();
        let bank = store.bank("bank").unwrap().unwrap();
        let mut fixture = Self {
            store,
            bank,
            _dir: dir,
        };
        for i in 0..n {
            let node = ["altar", "lab"][i as usize % 2];
            fixture.note(
                &[&format!("memory {i}")],
                &origin(node, node),
                1000 + i as i64,
            );
        }
        fixture
    }

    fn note(&mut self, texts: &[&str], origin: &Origin, at: i64) -> (MemoryId, u64, bool) {
        let texts: Vec<Entry> = texts.iter().map(|text| entry(text)).collect();
        let day = "2026-12-01".parse().unwrap();
        let stamp = Stamp {
            at: Some(at),
            origin,
        };
        let request = format!("{at}");
        self.store
            .note(&self.bank, day, &texts, &request, stamp)
            .unwrap()
    }

    fn summarize_all(&mut self) {
        while let Some(block) = self.gaps().pending().next() {
            let napper = origin("napper", "n");
            let stamp = Stamp {
                at: Some(5000),
                origin: &napper,
            };
            let text = entry(&format!("summary of {block}"));
            self.store.save(&self.bank, block, &text, stamp).unwrap();
        }
    }

    fn forget(&mut self, block: Block) -> usize {
        let who = origin("altar", "altar");
        let stamp = Stamp {
            at: Some(6000),
            origin: &who,
        };
        self.store.forget(&self.bank, block, stamp).unwrap()
    }

    fn gaps(&self) -> Gaps {
        Gaps::read(&self.store.read(&self.bank)).unwrap()
    }

    fn rows(&self, after: u64) -> Rows {
        self.store.read(&self.bank).rows(&self.bank, after).unwrap()
    }

    fn mark(&self) -> u64 {
        self.store.read(&self.bank).mark().unwrap()
    }
}

fn block(id: &str) -> Block {
    id.parse().unwrap()
}

#[test]
fn banks_are_listed_by_name_and_made_once() {
    let mut fixture = Fixture::new(0);
    for name in ["zeta", "alpha"] {
        assert!(fixture.store.create(name, 1).unwrap());
        assert!(!fixture.store.create(name, 2).unwrap());
    }
    let banks = fixture.store.banks().unwrap();
    let names: Vec<&str> = banks.iter().map(|bank| bank.name.as_str()).collect();
    assert_eq!(names, ["alpha", "bank", "zeta"]);
    assert_eq!(fixture.store.bank("beta").unwrap(), None);
}

#[test]
fn several_memories_are_written_under_one_request_or_found_again() {
    let mut fixture = Fixture::new(3);
    let who = origin("altar", "a");
    let texts = ["one", "two", "three"];
    assert_eq!(fixture.note(&texts, &who, 9000), (MemoryId(3), 3, true));
    assert_eq!(fixture.note(&texts, &who, 9000), (MemoryId(3), 3, false));
    assert_eq!(fixture.rows(0).memories.len(), 6);
}

#[test]
fn a_memory_remembers_who_wrote_it_and_when_after_a_restart() {
    let mut fixture = Fixture::new(4);
    fixture.store = Store::open(&fixture._dir.path().join("memory.sqlite")).unwrap();
    let read = fixture.store.read(&fixture.bank);
    let written = read.written(MemoryId(3)).unwrap();
    assert_eq!(written, Some((origin("lab", "lab"), Some(1003))));
    assert_eq!(read.written(MemoryId(4)).unwrap(), None);

    let altar = |who: &Origin| who.node == "altar";
    let ids = |found: Vec<mnemosyne::core::Memory>| -> Vec<u64> {
        found.iter().map(|memory| memory.id.0).collect()
    };
    assert_eq!(ids(read.newest(9, altar).unwrap()), [0, 2]);
    assert_eq!(ids(read.newest(1, altar).unwrap()), [2]);
    let since = read.since(1, altar).unwrap();
    assert_eq!(since.len(), 1);
    assert_eq!((since[0].0.node.as_str(), since[0].1.id.0), ("altar", 2));
    let tally = read.tally().unwrap();
    assert_eq!(
        (tally.memories, tally.summaries, tally.last),
        (4, 0, Some(1003))
    );
}

#[test]
fn a_read_at_a_mark_sees_what_was_written_by_it() {
    let mut fixture = Fixture::new(4);
    let mark = fixture.mark();
    fixture.summarize_all();
    fixture.note(&["later"], &origin("altar", "a"), 9000);
    let then = fixture.store.read_at(&fixture.bank, mark).unwrap();
    assert_eq!(then.memory_count().unwrap(), 4);
    assert_eq!(then.summary(block("0-1")).unwrap(), None);
    assert_eq!(then.level(2).unwrap().written, 0);
    let now = fixture.store.read(&fixture.bank);
    assert_eq!(now.memory_count().unwrap(), 5);
    assert_eq!(
        now.summary(block("0-1")).unwrap(),
        Some(entry("summary of 0-1"))
    );
}

#[test]
fn forgetting_drops_a_summary_and_the_blocks_that_cover_it_alone() {
    let mut fixture = Fixture::new(40);
    fixture.summarize_all();
    assert_eq!(
        fixture.forget(block("8-11")),
        4,
        "8-11, 8-15, 0-15 and 0-31"
    );
    let missing: Vec<String> = fixture.gaps().pending().map(|b| b.to_string()).collect();
    assert_eq!(missing, ["8-11", "8-15", "0-15", "0-31"]);
    assert_eq!(fixture.forget(block("8-11")), 0, "it is gone already");
    fixture.summarize_all();
    assert_eq!(fixture.gaps().count(), 0);
}

#[test]
fn a_block_saved_before_its_elders_leaves_them_waiting() {
    let mut fixture = Fixture::new(8);
    let who = origin("altar", "a");
    let stamp = Stamp {
        at: None,
        origin: &who,
    };
    let text = entry("third pair");
    fixture
        .store
        .save(&fixture.bank, block("4-5"), &text, stamp)
        .unwrap();
    let ready: Vec<String> = fixture.gaps().ready().map(|b| b.to_string()).collect();
    assert_eq!(ready, ["0-1", "2-3", "6-7"]);
    let rows = fixture.rows(0);
    assert_eq!(rows.summaries.len(), 1, "a block passed over is no summary");
}

/// A replica: what a browser holds, kept up to date with nothing but [`Rows`].
#[derive(Default)]
struct Replica {
    mark: u64,
    memories: Vec<MemoryRow>,
    summaries: std::collections::BTreeMap<(u64, u64), String>,
}

impl Replica {
    fn follow(&mut self, fixture: &Fixture) {
        let rows = fixture.rows(self.mark);
        for row in rows.memories {
            assert_eq!(row.0, self.memories.len() as u64);
            self.memories.push(row);
        }
        for SummaryRow(lo, size, _, origin, text) in rows.summaries {
            assert!(rows.origins.iter().any(|row| row.0 == origin));
            match text {
                Some(text) => self.summaries.insert((size, lo), text),
                None => self.summaries.remove(&(size, lo)),
            };
        }
        self.mark = rows.mark;
    }
}

#[test]
fn a_replica_that_follows_the_rows_holds_what_the_bank_holds() {
    let mut fixture = Fixture::new(20);
    let mut replica = Replica::default();
    replica.follow(&fixture);
    fixture.summarize_all();
    replica.follow(&fixture);
    fixture.forget(block("4-5"));
    fixture.note(&["more", "and more"], &origin("lab", "b"), 9000);
    replica.follow(&fixture);
    assert_eq!(replica.summaries.get(&(4, 4)), None);
    fixture.summarize_all();
    replica.follow(&fixture);

    let mut fresh = Replica::default();
    fresh.follow(&fixture);
    assert_eq!(replica.mark, fixture.mark());
    assert_eq!(replica.memories, fresh.memories);
    assert_eq!(replica.summaries, fresh.summaries);
    assert_eq!(fresh.summaries.len(), 11 + 5 + 2 + 1);
    let quiet = fixture.rows(replica.mark);
    assert!(quiet.memories.is_empty() && quiet.summaries.is_empty() && quiet.origins.is_empty());
}

#[test]
fn another_layout_is_refused_and_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("memory.sqlite");
    let db = rusqlite::Connection::open(&path).unwrap();
    db.pragma_update(None, "user_version", 1).unwrap();
    let error = Store::open(&path).err().unwrap().to_string();
    assert!(error.contains("layout 1"), "{error}");
}
