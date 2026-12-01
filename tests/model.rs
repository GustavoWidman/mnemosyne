use mnemosyne::core::{
    Block, BlockError, Date, DateError, Entry, EntryError, InMemory, Knob, KnobError, Knobs,
    MemoryId, Refusal, Span, ready,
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
    for id in [
        "", "1", "1-", "-1", "a-b", " 0-1", "0-1 ", "+0-1", "0--1", "0-1-2", "#0-1",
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
fn an_entry_limit_counts_utf8_bytes() {
    let knobs = Knobs::default();
    let two_byte = "é".repeat(140);
    assert!(knobs.entry(&two_byte).is_ok());
    assert_eq!(
        knobs.entry(&(two_byte + "x")),
        Err(EntryError::TooLong {
            bytes: 281,
            limit: 280
        })
    );
    assert_eq!(
        knobs.entry(&"€".repeat(94)),
        Err(EntryError::TooLong {
            bytes: 282,
            limit: 280
        })
    );
    assert!(knobs.entry(&"€".repeat(93)).is_ok());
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
fn summaries_are_saved_in_order_and_after_their_halves() {
    let mut memory = memory(8);
    let out_of_order = |b: &str| Err(Refusal::OutOfOrder { block: block(b) });
    assert_eq!(memory.save(block("2-3"), summary("s")), out_of_order("2-3"));
    assert_eq!(memory.save(block("0-1"), summary("s")), Ok(()));
    assert_eq!(memory.save(block("0-3"), summary("s")), out_of_order("0-3"));
    assert_eq!(memory.save(block("2-3"), summary("s")), Ok(()));
    assert_eq!(memory.save(block("0-3"), summary("s")), Ok(()));
    assert_eq!(memory.save(block("4-7"), summary("s")), out_of_order("4-7"));
    assert_eq!(
        memory.save(block("0-1"), summary("s")),
        Err(Refusal::Saved {
            block: block("0-1")
        })
    );
}

#[test]
fn ready_lists_every_block_that_can_be_saved_now() {
    let ids = |memory: &InMemory| -> Vec<String> {
        ready(memory)
            .unwrap()
            .iter()
            .map(|b| b.to_string())
            .collect()
    };
    let mut memory = memory(8);
    assert_eq!(ids(&memory), ["0-1"]);
    for b in ["0-1", "2-3", "4-5"] {
        memory.save(block(b), summary("s")).unwrap();
    }
    assert_eq!(ids(&memory), ["6-7", "0-3"]);
    for b in ids(&memory) {
        memory.save(block(&b), summary("s")).unwrap();
    }
    assert_eq!(ids(&memory), ["4-7"]);
    memory.save(block("4-7"), summary("s")).unwrap();
    assert_eq!(ids(&memory), ["0-7"]);
    memory.save(block("0-7"), summary("s")).unwrap();
    assert!(ids(&memory).is_empty());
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
