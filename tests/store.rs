//! The reads the dashboard makes of the store: who wrote what and when, newest first, and what
//! a forget would drop.

use mnemosyne::core::{Block, Entry, Memory, Snapshot, Span, next_nap};
use mnemosyne::store::{Stamp, Store, Written};

fn store() -> (Store, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let store = Store::open(&dir.path().join("memory.sqlite")).unwrap();
    (store, dir)
}

fn entry(text: &str) -> Entry {
    Entry::stored(text).unwrap()
}

/// Notes `n` memories into `bank`, memory `i` written by `sources[i % len]` at `1000 + i`.
fn fill(store: &mut Store, bank: &str, n: u64, sources: &[&str]) {
    store.create(bank).unwrap();
    for i in 0..n {
        let source = sources[i as usize % sources.len()];
        let stamp = Stamp {
            at: 1000 + i as i64,
            source,
        };
        let text = entry(&format!("memory {i}"));
        let request = format!("{bank}-{i}");
        store
            .note(bank, "2026-12-01".parse().unwrap(), &text, &request, stamp)
            .unwrap();
    }
}

fn summarize_all(store: &mut Store, bank: &str, at: i64) {
    while let Some(block) = next_nap(&store.read(bank)).unwrap() {
        let stamp = Stamp {
            at,
            source: "napper",
        };
        let text = entry(&format!("summary of {block}"));
        store.save(bank, block, &text, stamp).unwrap();
    }
}

fn summaries(store: &Store, bank: &str) -> Vec<Block> {
    let contents = store.export(bank, Default::default()).unwrap();
    contents
        .summaries
        .into_iter()
        .map(|(block, _)| block)
        .collect()
}

#[test]
fn banks_are_listed_by_name() {
    let (mut store, _dir) = store();
    for bank in ["zeta", "alpha", "mid"] {
        store.create(bank).unwrap();
    }
    assert_eq!(store.banks().unwrap(), ["alpha", "mid", "zeta"]);
}

#[test]
fn the_log_reads_newest_first_with_who_wrote_each_memory() {
    let (mut store, _dir) = store();
    fill(&mut store, "bank", 5, &["laptop", "server"]);
    fill(&mut store, "other", 3, &["elsewhere"]);
    let read = store.read("bank");

    let mut rows: Vec<(u64, Written)> = Vec::new();
    read.each_written(None, |memory: Memory, written| {
        rows.push((memory.id.0, written));
        Ok(())
    })
    .unwrap();
    let ids: Vec<u64> = rows.iter().map(|(id, _)| *id).collect();
    assert_eq!(ids, [4, 3, 2, 1, 0]);
    assert_eq!(
        rows[0].1,
        Written {
            at: 1004,
            source: "laptop".to_owned()
        }
    );

    let mut server = Vec::new();
    read.each_written(Some("server"), |memory, written| {
        assert_eq!(written.source, "server");
        server.push(memory.id.0);
        Ok(())
    })
    .unwrap();
    assert_eq!(server, [3, 1]);

    assert_eq!(
        read.sources().unwrap(),
        [("laptop".to_owned(), 3), ("server".to_owned(), 2)]
    );
}

#[test]
fn a_memory_and_a_summary_each_say_who_wrote_them_and_the_last_write_wins() {
    let (mut store, _dir) = store();
    store.create("empty").unwrap();
    assert_eq!(store.read("empty").last_written().unwrap(), None);

    fill(&mut store, "bank", 4, &["laptop"]);
    let last = store.read("bank").last_written().unwrap().unwrap();
    assert_eq!((last.at, last.source.as_str()), (1003, "laptop"));

    summarize_all(&mut store, "bank", 5000);
    let read = store.read("bank");
    assert_eq!(read.summary_count().unwrap(), 3);
    let last = read.last_written().unwrap().unwrap();
    assert_eq!((last.at, last.source.as_str()), (5000, "napper"));

    let memory = read.written(Span::Memory(mnemosyne::core::MemoryId(2)));
    assert_eq!(memory.unwrap().unwrap().at, 1002);
    let block = Block::new(0, 4).unwrap();
    assert_eq!(
        read.written(Span::Block(block)).unwrap().unwrap().source,
        "napper"
    );
    let bare = Block::new(4, 4).unwrap();
    assert_eq!(read.written(Span::Block(bare)).unwrap(), None);
}

#[test]
fn a_read_at_a_mark_counts_only_what_was_written_by_it() {
    let (mut store, _dir) = store();
    fill(&mut store, "bank", 2, &["laptop"]);
    let mark = store.read("bank").mark().unwrap();
    summarize_all(&mut store, "bank", 5000);
    let then = store.read_at("bank", mark).unwrap();
    assert_eq!(then.summary_count().unwrap(), 0);
    assert_eq!(then.last_written().unwrap().unwrap().at, 1001);
}

#[test]
fn forgets_lists_exactly_what_forget_drops() {
    for (lo, size) in [(0, 2), (4, 2), (8, 4), (0, 8), (16, 16), (30, 2)] {
        let (mut store, _dir) = store();
        fill(&mut store, "bank", 40, &["laptop"]);
        summarize_all(&mut store, "bank", 5000);
        let block = Block::new(lo, size).unwrap();
        let before = summaries(&store, "bank");
        let listed = store.forgets("bank", block).unwrap();
        let gone = store.forget("bank", block).unwrap();
        let after = summaries(&store, "bank");
        let dropped: Vec<Block> = before
            .iter()
            .filter(|block| !after.contains(block))
            .copied()
            .collect();
        assert_eq!(listed, dropped, "#{block}");
        assert_eq!(listed.len(), gone, "#{block}");
        assert_eq!(listed[0], block, "#{block} goes first");
    }
}
