//! The tree arithmetic against fixtures computed by OptMem itself; see golden/generate.py.

use std::collections::HashMap;
use std::convert::Infallible;

use mnemosyne::core::{Block, Gaps, Level, MemoryId, Span, cover, paginate};

fn numbers<T: std::str::FromStr>(list: &str, separator: char) -> Vec<T> {
    if list == "-" {
        return Vec::new();
    }
    list.split(separator)
        .map(|n| n.parse().ok().expect("a number"))
        .collect()
}

#[test]
fn cover_matches_optmem() {
    let mut cases = 0;
    for line in include_str!("golden/cover.txt").lines() {
        let mut words = line.split(' ');
        let budget: usize = words.next().unwrap().parse().unwrap();
        let t: u64 = words.next().unwrap().parse().unwrap();
        let mut expected = Vec::new();
        let mut lo = 0;
        for run in words {
            let (size, count) = run.split_once('x').unwrap();
            let (size, count): (u64, u64) = (size.parse().unwrap(), count.parse().unwrap());
            for _ in 0..count {
                expected.push(if size == 1 {
                    Span::Memory(MemoryId(lo))
                } else {
                    Span::Block(Block::new(lo, size).unwrap())
                });
                lo += size;
            }
        }
        assert_eq!(cover(t, budget), expected, "cover({t}, {budget})");
        cases += 1;
    }
    assert!(cases > 1500, "only {cases} cover cases");
}

#[test]
fn pending_matches_optmem() {
    for line in include_str!("golden/pending.txt").lines() {
        let (state, rest) = line.split_once(" = ").unwrap();
        let (blocks, count) = rest.rsplit_once(';').unwrap();
        let (t, levels) = state.split_once(' ').unwrap();
        let t: u64 = t.parse().unwrap();
        let levels: HashMap<u64, u64> = numbers::<String>(levels, ',')
            .iter()
            .map(|pair| {
                let (size, len) = pair.split_once(':').unwrap();
                (size.parse().unwrap(), len.parse().unwrap())
            })
            .collect();
        let level = |size| {
            Ok::<_, Infallible>(Level {
                written: levels.get(&size).copied().unwrap_or(0),
                missing: Vec::new(),
            })
        };
        let gaps = Gaps::new(t, level).unwrap();
        let expected: Vec<Block> = blocks
            .split_whitespace()
            .map(|id| id.parse().unwrap())
            .collect();

        let actual: Vec<Block> = gaps.pending().collect();
        assert_eq!(actual, expected, "pending at {state}");
        let count: u64 = count.trim().parse().unwrap();
        assert_eq!(gaps.count(), count, "how many wait at {state}");
    }
}

#[test]
fn paginate_matches_optmem() {
    for line in include_str!("golden/paginate.txt").lines() {
        let (input, parts) = line.split_once(" = ").unwrap();
        let mut words = input.split(' ');
        let part_bytes: usize = words.next().unwrap().parse().unwrap();
        let part_lines: usize = words.next().unwrap().parse().unwrap();
        let lines: Vec<String> = numbers::<usize>(words.next().unwrap(), ',')
            .into_iter()
            .map(|bytes| "é".repeat(bytes / 2) + &"x".repeat(bytes % 2))
            .collect();
        let expected: Vec<usize> = numbers(parts, ',');

        let actual: Vec<usize> = paginate(&lines, part_bytes, part_lines)
            .iter()
            .map(|part| part.len())
            .collect();
        assert_eq!(actual, expected, "paginate {input}");
    }
}
