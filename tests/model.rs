use mnemosyne::core::{
    Block, BlockError, Date, DateError, Entry, EntryError, Gaps, InMemory, Knob, KnobError, Knobs,
    MemoryId, Range, RangeError, Refusal, Snapshot, Span, split,
};

fn block(id: &str) -> Block {
    id.parse().unwrap()
}

#[test]
fn a_block_id_reads_back_as_written() {
    for id in ["0-1", "4-5", "8-11", "16-31", "0-1023", "1024-2047"] {
        assert_eq!(block(id).to_string(), id);
    }
    let parsed = block("16-31");
    assert_eq!((parsed.lo(), parsed.size(), parsed.end()), (16, 16, 32));
    assert_eq!(Block::new(16, 16), Ok(parsed));
}

#[test]
fn a_block_id_must_name_an_aligned_power_of_two_of_at_least_two() {
    for id in ["5-6", "0-0", "0-2", "2-5", "3-1", "8-23"] {
        assert_eq!(id.parse::<Block>(), Err(BlockError::NotABlock), "{id}");
    }
    let last = format!("{}-{}", u64::MAX - 1, u64::MAX);
    assert_eq!(last.parse::<Block>(), Err(BlockError::NotABlock));
    assert_eq!(Block::new(3, 2), Err(BlockError::NotABlock));
    assert_eq!(Block::new(0, 6), Err(BlockError::NotABlock));
}

#[test]
fn a_block_id_is_two_plain_numbers_joined_by_a_dash() {
    assert_eq!("#0-1".parse(), Ok(block("0-1")), "as replies print it");
    for id in [
        "", "1", "1-", "-1", "a-b", " 0-1", "0-1 ", "+0-1", "0--1", "0-1-2", "##0-1",
    ] {
        assert_eq!(id.parse::<Block>(), Err(BlockError::Malformed), "{id:?}");
    }
    let huge = format!("0-{}0", u64::MAX);
    assert_eq!(huge.parse::<Block>(), Err(BlockError::Malformed));
}

#[test]
fn a_block_splits_into_two_halves_down_to_single_memories() {
    assert_eq!(
        block("0-3").halves(),
        [Span::Block(block("0-1")), Span::Block(block("2-3"))]
    );
    assert_eq!(
        block("6-7").halves(),
        [Span::Memory(MemoryId(6)), Span::Memory(MemoryId(7))]
    );
}

#[test]
fn a_range_is_any_run_of_memories_or_one() {
    let range = |s: &str| s.parse::<Range>().map(|r| (r.lo(), r.end()));
    for text in ["2330-2341", "#2330-2341", "#2330-#2341", "2330..2341"] {
        assert_eq!(range(text), Ok((2330, 2342)), "{text}");
    }
    assert_eq!(range("#7"), Ok((7, 8)));
    assert_eq!("7".parse::<Range>().unwrap().single(), Some(MemoryId(7)));
    assert_eq!("7-8".parse::<Range>().unwrap().single(), None);
    for text in ["", "#", "8-7", "a", "-1", "1-", "1-2-3"] {
        assert_eq!(range(text), Err(RangeError), "{text:?}");
    }
}

#[test]
fn a_range_splits_into_even_aligned_pieces_within_the_budget() {
    let pieces = |lo, end, budget| -> Vec<(u64, u64)> {
        split(lo, end, budget)
            .iter()
            .map(|span| (span.lo(), span.size()))
            .collect()
    };
    let eights: Vec<(u64, u64)> = (0..16).map(|i| (i * 8, 8)).collect();
    assert_eq!(pieces(0, 128, 16), eights, "a block opens into one size");
    assert_eq!(pieces(6, 8, 16), [(6, 1), (7, 1)]);
    for (lo, end) in [
        (0, 1),
        (3, 4),
        (2330, 2342),
        (1, 1000),
        (0, 2341),
        (5, 12_345),
    ] {
        let pieces = pieces(lo, end, 16);
        let mut at = lo;
        for (start, size) in &pieces {
            assert_eq!(*start, at, "{lo}..{end} has no gap");
            assert!(
                size.is_power_of_two() && start % size == 0,
                "{start}+{size}"
            );
            at += size;
        }
        assert_eq!(at, end, "{lo}..{end} is covered");
        let fewest = split(lo, end, 1).len();
        assert!(pieces.len() <= fewest.max(16), "{lo}..{end}");
        assert!(end - lo <= 16 || pieces.len() > 8, "{lo}..{end} opens");
    }
}

#[test]
fn an_entry_is_trimmed() {
    let entry = Entry::new("  \t hello world \n", 280).unwrap();
    assert_eq!(entry.as_str(), "hello world");
}

#[test]
fn an_entry_rejects_every_line_break_python_splits_on() {
    let breaks = [
        "\n", "\r", "\r\n", "\x0b", "\x0c", "\x1c", "\x1d", "\x1e", "\u{85}", "\u{2028}",
        "\u{2029}",
    ];
    for separator in breaks {
        let text = format!("first{separator}second");
        assert_eq!(
            Entry::new(&text, 280),
            Err(EntryError::Lines(2)),
            "{separator:?}"
        );
    }
    assert_eq!(Entry::new("a\n\nb\rc", 280), Err(EntryError::Lines(4)));
}

#[test]
fn an_entry_is_not_empty() {
    for text in ["", "   ", "\n\t\r\n", "\u{2028}"] {
        assert_eq!(Entry::new(text, 280), Err(EntryError::Empty), "{text:?}");
    }
}

#[test]
fn an_entry_holds_a_letter_or_a_digit() {
    for text in ["-", " -- ", "...", "\u{2026}"] {
        let wordless = EntryError::Wordless(text.trim().to_owned());
        assert_eq!(Entry::new(text, 280), Err(wordless), "{text:?}");
    }
    for text in ["#2", "ok", "é", "日本"] {
        assert!(Entry::new(text, 280).is_ok(), "{text:?}");
    }
    assert_eq!(
        Entry::stored("-").map(|entry| entry.to_string()),
        Ok("-".to_owned())
    );
}

#[test]
fn an_entry_limit_counts_utf8_bytes() {
    let knobs = Knobs::default();
    let two_byte = "é".repeat(140);
    assert!(knobs.entry(&two_byte).is_ok());
    assert_eq!(
        knobs.entry(&format!("{two_byte}x")),
        Err(EntryError::TooLong {
            bytes: 281,
            limit: 280,
            fits: two_byte.clone()
        })
    );
    assert_eq!(
        knobs.entry(&"日".repeat(94)),
        Err(EntryError::TooLong {
            bytes: 282,
            limit: 280,
            fits: "日".repeat(93)
        })
    );
    assert!(knobs.entry(&"日".repeat(93)).is_ok());
}

#[test]
fn an_entry_that_is_too_long_says_where_the_limit_falls() {
    let text = format!("{} the last words that fit and one more", "x".repeat(20));
    let error = Entry::new(&text, 45).unwrap_err().to_string();
    assert!(
        error.contains("57 bytes, 12 over the limit of 45"),
        "{error}"
    );
    assert!(
        error.contains("up to \"the last words that fit\""),
        "{error}"
    );
}

#[test]
fn a_date_is_a_real_calendar_day() {
    assert_eq!(
        "2024-02-29".parse::<Date>().unwrap().to_string(),
        "2024-02-29"
    );
    assert_eq!("2000-02-29".parse::<Date>().unwrap().day(), 29);
    for day in [
        "2023-02-29",
        "1900-02-29",
        "2026-13-01",
        "2026-04-31",
        "2026-00-10",
        "0000-01-01",
    ] {
        assert_eq!(day.parse::<Date>(), Err(DateError::NotADay), "{day}");
    }
    for day in [
        "26-12-01",
        "2026-1-01",
        "2026/12/01",
        "2026-12-01 ",
        "２０２６-12-01",
    ] {
        assert_eq!(day.parse::<Date>(), Err(DateError::Shape), "{day}");
    }
}

fn memory(len: u64) -> InMemory {
    let mut memory = InMemory::new();
    for i in 0..len {
        memory.note(day(), Entry::new(&format!("memory {i}"), 280).unwrap());
    }
    memory
}

fn day() -> Date {
    "2026-12-01".parse().unwrap()
}

fn summary(text: &str) -> Entry {
    Entry::new(text, 280).unwrap()
}

#[test]
fn a_summary_is_saved_only_once_its_memories_exist() {
    let mut memory = memory(3);
    let refused = memory.save(block("2-3"), summary("late"));
    assert_eq!(
        refused,
        Err(Refusal::Incomplete {
            block: block("2-3"),
            len: 3
        })
    );
}

#[test]
fn a_summary_is_saved_once_and_after_its_halves() {
    let mut memory = memory(8);
    let early = |b: &str| Err(Refusal::Early { block: block(b) });
    assert_eq!(memory.save(block("2-3"), summary("s")), Ok(()));
    assert_eq!(memory.save(block("0-3"), summary("s")), early("0-3"));
    assert_eq!(memory.save(block("0-1"), summary("s")), Ok(()));
    assert_eq!(memory.save(block("0-3"), summary("s")), Ok(()));
    assert_eq!(memory.save(block("4-7"), summary("s")), early("4-7"));
    assert_eq!(
        memory.save(block("0-1"), summary("s")),
        Err(Refusal::Saved {
            block: block("0-1")
        })
    );
}

fn ids(blocks: impl Iterator<Item = Block>) -> Vec<String> {
    blocks.map(|block| block.to_string()).collect()
}

fn gaps(memory: &InMemory) -> Gaps {
    Gaps::read(memory).unwrap()
}

#[test]
fn ready_lists_every_block_that_can_be_saved_now() {
    let mut memory = memory(8);
    assert_eq!(ids(gaps(&memory).ready()), ["0-1", "2-3", "4-5", "6-7"]);
    for b in ["0-1", "2-3", "6-7"] {
        memory.save(block(b), summary("s")).unwrap();
    }
    assert_eq!(ids(gaps(&memory).ready()), ["4-5", "0-3"]);
    for b in ["4-5", "0-3"] {
        memory.save(block(b), summary("s")).unwrap();
    }
    assert_eq!(ids(gaps(&memory).ready()), ["4-7"]);
    memory.save(block("4-7"), summary("s")).unwrap();
    assert_eq!(ids(gaps(&memory).ready()), ["0-7"]);
    memory.save(block("0-7"), summary("s")).unwrap();
    assert_eq!(gaps(&memory).count(), 0);
}

#[test]
fn forgetting_a_summary_leaves_the_ones_not_built_on_it() {
    let mut memory = memory(16);
    while let Some(next) = gaps(&memory).pending().next() {
        memory.save(next, summary(&format!("of {next}"))).unwrap();
    }
    memory.forget(block("4-7"));
    assert_eq!(ids(gaps(&memory).pending()), ["4-7", "0-7", "0-15"]);
    assert_eq!(ids(gaps(&memory).ready()), ["4-7"]);
    for kept in ["4-5", "6-7", "0-3", "8-11", "8-15"] {
        assert!(memory.summary(block(kept)).unwrap().is_some(), "{kept}");
    }
    for block in ["4-7", "0-7", "0-15"].map(block) {
        memory.save(block, summary("again")).unwrap();
    }
    assert_eq!(gaps(&memory).count(), 0);
}

#[test]
fn a_setting_names_a_knob_and_a_whole_number() {
    let mut knobs = Knobs::default();
    knobs.apply("wake_lines=120").unwrap();
    knobs.apply(" PART_LINES = 40 ").unwrap();
    assert_eq!((knobs.wake_lines, knobs.part_lines), (120, 40));
    knobs.apply("wake_lines=").unwrap();
    assert_eq!(knobs.wake_lines, 96, "an empty value restores the default");

    let before = knobs;
    for (setting, error) in [
        ("wake_lines", KnobError::Shape("wake_lines".to_owned())),
        ("lines=3", KnobError::Unknown("lines".to_owned())),
        ("part_bytes=0", value(Knob::PartBytes, "0")),
        ("part_bytes=-5", value(Knob::PartBytes, "-5")),
        ("part_bytes=1.5", value(Knob::PartBytes, "1.5")),
        ("entry_bytes=281", value(Knob::EntryBytes, "281")),
    ] {
        assert_eq!(knobs.apply(setting), Err(error), "{setting}");
    }
    assert_eq!(knobs, before, "a refused setting changes nothing");
    knobs.apply("entry_bytes=280").unwrap();
}

fn value(knob: Knob, value: &str) -> KnobError {
    KnobError::Value {
        knob,
        value: value.to_owned(),
    }
}

#[test]
fn the_knob_listing_marks_what_differs_from_the_default() {
    let mut knobs = Knobs::default();
    knobs.apply("part_lines=3").unwrap();
    let shown = knobs.show();
    let lines: Vec<&str> = shown.lines().collect();
    assert_eq!(lines.len(), 4);
    assert!(lines[0].starts_with("wake_lines") && lines[0].contains(" 96 "));
    assert!(!lines[0].contains("default"));
    assert!(lines[3].starts_with("part_lines") && lines[3].ends_with("(default 500)"));
}
