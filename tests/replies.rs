use mnemosyne::core::{
    Block, Date, Entry, Error, InMemory, Knobs, MemoryId, Part, Pattern, Recall, Refusal, View,
    Voice, cover, next_nap,
};

fn cli() -> Voice {
    Voice::Cli {
        program: "mnem".to_owned(),
    }
}

fn voices() -> [Voice; 2] {
    [cli(), Voice::Mcp]
}

fn block(id: &str) -> Block {
    id.parse().unwrap()
}

fn entry(text: &str) -> Entry {
    Entry::new(text, 280).unwrap()
}

fn memories(len: u64, bytes: usize) -> InMemory {
    let mut memory = InMemory::new();
    for _ in 0..len {
        note(&mut memory, bytes);
    }
    memory
}

fn note(memory: &mut InMemory, bytes: usize) -> MemoryId {
    let date: Date = "2026-12-01".parse().unwrap();
    let id = next_id(memory);
    let text = format!("{:.<bytes$}", format!("memory {id}"));
    memory.note(date, entry(&text))
}

fn next_id(memory: &InMemory) -> u64 {
    use mnemosyne::core::Snapshot;
    memory.memory_count().unwrap()
}

fn summarize(memory: &mut InMemory, upto: u64, bytes: usize) {
    while let Some(next) = next_nap(memory).unwrap() {
        if next.end() > upto {
            break;
        }
        let text = format!("{:.<bytes$}", format!("summary of {next}"));
        memory.save(next, entry(&text)).unwrap();
    }
}

fn view<'a>(memory: &'a InMemory, knobs: &'a Knobs, voice: &'a Voice) -> View<'a, InMemory> {
    View {
        snapshot: memory,
        knobs,
        voice,
    }
}

fn nothing() -> Result<Option<String>, std::convert::Infallible> {
    Ok(None)
}

fn last_line(text: &str) -> &str {
    text.lines().last().unwrap()
}

#[test]
fn wake_prints_every_memory_when_they_fit() {
    let memory = memories(3, 0);
    let knobs = Knobs::default();
    let text = view(&memory, &knobs, &cli())
        .wake(Part::Number(1), nothing)
        .unwrap();
    assert_eq!(
        text,
        "#0 2026-12-01 memory 0\n#1 2026-12-01 memory 1\n#2 2026-12-01 memory 2\nEnd of memory."
    );
}

#[test]
fn wake_prints_summaries_where_the_cover_folds_memories() {
    let mut memory = memories(16, 0);
    summarize(&mut memory, 16, 0);
    let knobs = Knobs {
        wake_lines: 2,
        ..Knobs::default()
    };
    let text = view(&memory, &knobs, &cli())
        .wake(Part::Number(1), nothing)
        .unwrap();
    assert_eq!(
        text,
        "#0-7 summary of 0-7\n#8-15 summary of 8-15\nEnd of memory."
    );
}

#[test]
fn wake_prints_the_halves_of_a_block_with_no_summary() {
    let knobs = Knobs {
        wake_lines: 2,
        ..Knobs::default()
    };
    let mut memory = memories(16, 0);
    for b in ["0-1", "2-3", "4-5", "6-7", "8-9", "10-11", "12-13", "14-15"] {
        memory.save(block(b), entry(&format!("pair {b}"))).unwrap();
    }
    for b in ["0-3", "4-7", "8-11"] {
        memory.save(block(b), entry(&format!("quad {b}"))).unwrap();
    }
    let text = view(&memory, &knobs, &cli())
        .wake(Part::Number(1), nothing)
        .unwrap();
    assert_eq!(
        text,
        "#0-3 quad 0-3\n#4-7 quad 4-7\n#8-11 quad 8-11\n#12-13 pair 12-13\n#14-15 pair 14-15\n\
         End of memory."
    );

    let bare = memories(16, 0);
    let text = view(&bare, &knobs, &cli())
        .wake(Part::Number(1), nothing)
        .unwrap();
    assert_eq!(text.lines().count(), 17, "16 memories and the end line");
}

#[test]
fn wake_without_summaries_prints_one_line_per_memory_in_order() {
    let memory = memories(500, 0);
    let knobs = Knobs::default();
    let text = view(&memory, &knobs, &cli())
        .wake(Part::Number(1), nothing)
        .unwrap();
    let lines: Vec<&str> = text.lines().filter(|l| l.starts_with('#')).collect();
    assert_eq!(lines.len(), 500);
    assert!(
        lines
            .iter()
            .enumerate()
            .all(|(i, l)| l.starts_with(&format!("#{i} ")))
    );
}

#[test]
fn wake_with_summaries_prints_one_line_per_cover_span() {
    let mut memory = memories(1000, 0);
    summarize(&mut memory, 1000, 0);
    let knobs = Knobs::default();
    let text = view(&memory, &knobs, &cli())
        .wake(Part::Number(1), nothing)
        .unwrap();
    let lines = text.lines().filter(|l| l.starts_with('#')).count();
    assert_eq!(lines, cover(1000, 96).len());
    assert_eq!(lines, 96);
}

fn read_all(memory: &InMemory, knobs: &Knobs, voice: &Voice) -> Vec<String> {
    let view = view(memory, knobs, voice);
    let mut parts = Vec::new();
    let mut part = 1;
    loop {
        let text = view.wake(Part::Number(part), nothing).unwrap();
        let end = last_line(&text).to_owned();
        parts.push(text);
        if end == "End of memory." {
            return parts;
        }
        part += 1;
        assert!(part < 100, "wake never ends");
    }
}

#[test]
fn parts_split_the_document_without_losing_or_repeating_a_line() {
    let knobs = Knobs::default();
    let memory = memories(300, 270);
    let parts = read_all(&memory, &knobs, &cli());
    let ids: Vec<String> = parts
        .iter()
        .flat_map(|part| part.lines())
        .filter(|line| line.starts_with('#'))
        .map(|line| line.split(' ').next().unwrap().to_owned())
        .collect();
    let expected: Vec<String> = (0..300).map(|i| format!("#{i}")).collect();
    assert_eq!(ids, expected);
    for part in &parts {
        assert!(
            part.len() <= knobs.part_bytes + 200,
            "a part stays near the byte cap"
        );
    }
}

#[test]
fn the_whole_document_is_every_part_with_nothing_between_them() {
    let knobs = Knobs::default();
    let memory = memories(300, 270);
    let voice = cli();
    let parts = read_all(&memory, &knobs, &voice);
    assert!(parts.len() > 1, "the document spans several parts");
    let lines: Vec<&str> = parts
        .iter()
        .flat_map(|part| part.lines())
        .filter(|line| line.starts_with('#'))
        .collect();
    let mut expected = lines.join("\n");
    expected.push_str("\nEnd of memory.\n\nA prompt.");
    let prompt = || Ok::<_, std::convert::Infallible>(Some("A prompt.".to_owned()));
    let whole = view(&memory, &knobs, &voice).wake(Part::All, prompt);
    assert_eq!(whole.unwrap(), expected);

    let empty = InMemory::new();
    let text = view(&empty, &knobs, &voice).wake(Part::All, nothing);
    assert!(text.unwrap().starts_with("The memory is empty."));
}

#[test]
fn every_part_but_the_last_ends_with_the_command_for_the_next() {
    let knobs = Knobs::default();
    let memory = memories(300, 270);
    let commands: [fn(usize) -> String; 2] = [
        |part| format!("mnem wake {part} 300"),
        |part| format!("wake(part={part}, mark=300)"),
    ];
    for (voice, command) in voices().iter().zip(commands) {
        let parts = read_all(&memory, &knobs, voice);
        let count = parts.len();
        assert!(count > 2, "{count} parts");
        for (i, part) in parts.iter().enumerate() {
            let number = i + 1;
            let header =
                format!("Memory as of 300 memories, part {number} of {count}, oldest first.");
            assert_eq!(part.lines().next().unwrap(), header);
            if number < count {
                assert!(last_line(part).ends_with(&format!(": {}", command(number + 1))));
            } else {
                assert_eq!(last_line(part), "End of memory.");
            }
        }
    }
}

#[test]
fn the_last_part_ends_with_the_compression_prompt_it_is_handed() {
    let knobs = Knobs::default();
    let memory = memories(5, 0);
    let expected = [
        "Save it: mnem nap 0-1 \"<one line>\"",
        "Save it: nap(block=\"0-1\", text=\"<one line>\")",
    ];
    for (voice, save) in voices().iter().zip(expected) {
        let view = view(&memory, &knobs, voice);
        let next = next_nap(&memory).unwrap();
        assert_eq!(next, Some(block("0-1")));
        let text = view
            .wake(Part::Number(1), || {
                next.map(|b| view.compression(b)).transpose()
            })
            .unwrap();
        assert!(
            text.contains("End of memory.\n\nCompress #0-1 into one line of at most 280 bytes.")
        );
        assert!(text.contains("\n  #0 2026-12-01 memory 0\n  #1 2026-12-01 memory 1\n"));
        assert!(text.contains("\n2 compressions wait after this one.\n"));
        assert_eq!(last_line(&text), save);
    }
}

#[test]
fn a_compression_of_a_large_block_shows_its_two_half_summaries() {
    let mut memory = memories(32, 0);
    summarize(&mut memory, 32, 0);
    let knobs = Knobs::default();
    let text = view(&memory, &knobs, &cli())
        .compression(block("0-31"))
        .unwrap();
    let body: Vec<&str> = text.lines().filter(|l| l.starts_with("  ")).collect();
    assert_eq!(
        body,
        ["  #0-15 summary of 0-15", "  #16-31 summary of 16-31"]
    );

    let text = view(&memory, &knobs, &cli())
        .compression(block("0-15"))
        .unwrap();
    assert_eq!(text.lines().filter(|l| l.starts_with("  #")).count(), 16);
}

#[test]
fn an_empty_memory_asks_for_its_first_note() {
    let memory = InMemory::new();
    let knobs = Knobs::default();
    let expected = ["mnem note \"<one line>\"", "note(text=\"<one line>\")"];
    for (voice, note) in voices().iter().zip(expected) {
        let text = view(&memory, &knobs, voice)
            .wake(Part::Number(1), nothing)
            .unwrap();
        assert!(text.ends_with(note), "{text}");
    }
}

#[test]
fn wake_refuses_a_missing_part() {
    let memory = memories(10, 0);
    let knobs = Knobs::default();
    let voice = cli();
    let view = view(&memory, &knobs, &voice);
    for part in [0, 2] {
        assert_eq!(
            view.wake(Part::Number(part), nothing),
            Err(Error::Refused(Refusal::NoPart { part, parts: 1 }))
        );
    }
}

#[test]
fn zoom_opens_a_block_into_its_halves() {
    let mut memory = memories(7, 0);
    memory.save(block("0-1"), entry("first pair")).unwrap();
    let knobs = Knobs::default();
    let voice = cli();
    let view = view(&memory, &knobs, &voice);
    assert_eq!(
        view.zoom(block("0-3")).unwrap(),
        "#0-1 first pair\n#2-3 has no summary yet. Open it: mnem zoom 2-3"
    );
    assert_eq!(
        view.zoom(block("2-3")).unwrap(),
        "#2 2026-12-01 memory 2\n#3 2026-12-01 memory 3"
    );
    assert_eq!(
        view.zoom(block("6-7")).unwrap(),
        "#6 2026-12-01 memory 6",
        "the half past the last memory is left out"
    );
    assert_eq!(
        view.zoom(block("8-15")),
        Err(Error::Refused(Refusal::Outside {
            block: block("8-15"),
            len: 7
        }))
    );
}

#[test]
fn every_refusal_ends_with_a_command_in_both_voices() {
    let refusals = [
        Refusal::Future { mark: 9, now: 3 },
        Refusal::NoPart { part: 4, parts: 2 },
        Refusal::Outside {
            block: block("8-15"),
            len: 3,
        },
        Refusal::Incomplete {
            block: block("2-3"),
            len: 3,
        },
        Refusal::Saved {
            block: block("0-1"),
        },
        Refusal::OutOfOrder {
            block: block("2-3"),
        },
    ];
    for refusal in refusals {
        let cli = refusal.render(&cli());
        let mcp = refusal.render(&Voice::Mcp);
        assert!(
            cli.ends_with(": mnem wake") || cli.ends_with(": mnem nap"),
            "{cli}"
        );
        assert!(
            mcp.ends_with(": wake()") || mcp.ends_with(": nap()"),
            "{mcp}"
        );
    }
}

#[test]
fn a_saved_note_or_summary_hands_over_the_next_compression() {
    let mut memory = memories(1, 0);
    let knobs = Knobs::default();
    let id = note(&mut memory, 0);
    let next = next_nap(&memory).unwrap();
    let text = view(&memory, &knobs, &cli()).noted(id, next).unwrap();
    assert!(text.starts_with("Saved as #1.\n\nCompress #0-1"));
    assert_eq!(last_line(&text), "Save it: mnem nap 0-1 \"<one line>\"");

    memory.save(block("0-1"), entry("pair")).unwrap();
    let next = next_nap(&memory).unwrap();
    let text = view(&memory, &knobs, &Voice::Mcp)
        .saved(block("0-1"), next)
        .unwrap();
    assert_eq!(
        text,
        "Saved the summary of #0-1.\n\nNothing left to compress."
    );
}

fn recall(memory: &InMemory, pattern: &str, knobs: &Knobs) -> String {
    use mnemosyne::core::Snapshot;
    let mut recall = Recall::new(pattern.parse().unwrap(), knobs);
    for id in 0..memory.memory_count().unwrap() {
        recall.offer(&memory.memory(MemoryId(id)).unwrap());
    }
    recall.render(&cli())
}

#[test]
fn recall_matches_the_memory_line_ignoring_case() {
    let memory = memories(12, 0);
    let knobs = Knobs::default();
    assert_eq!(
        recall(&memory, "MEMORY 1[01]$", &knobs),
        "#10 2026-12-01 memory 10\n#11 2026-12-01 memory 11\n2 matches."
    );
    assert_eq!(
        recall(&memory, "^#3 ", &knobs),
        "#3 2026-12-01 memory 3\n1 match."
    );
    assert_eq!(recall(&memory, "nothing", &knobs), "No memory matches.");
}

#[test]
fn recall_keeps_the_newest_matches_that_fit_one_part() {
    let memory = memories(12, 0);
    let knobs = Knobs {
        part_bytes: 75,
        ..Knobs::default()
    };
    assert_eq!(
        recall(&memory, "memory", &knobs),
        "#9 2026-12-01 memory 9\n#10 2026-12-01 memory 10\n#11 2026-12-01 memory 11\n\
         The newest 3 of 12 matches. Narrow the pattern: mnem recall \"<pattern>\""
    );
}

#[test]
fn recall_rejects_a_pattern_that_is_not_a_regex() {
    assert!("(unclosed".parse::<Pattern>().is_err());
}

#[test]
fn the_instructions_name_each_command_in_the_voice_they_are_read_in() {
    let cli = mnemosyne::core::instructions(&cli());
    for command in [
        "mnem wake",
        "mnem note \"<one line>\"",
        "mnem recall",
        "mnem zoom 0-15",
    ] {
        assert!(cli.contains(command), "{command} missing from:\n{cli}");
    }
    let mcp = mnemosyne::core::instructions(&Voice::Mcp);
    for call in [
        "wake()",
        "note(text=",
        "recall(pattern=",
        "zoom(block=\"0-15\")",
    ] {
        assert!(mcp.contains(call), "{call} missing from:\n{mcp}");
    }
    assert!(!mcp.contains("mnem"), "{mcp}");
    for text in [&cli, &mcp] {
        assert!(text.contains("End of memory."), "{text}");
        assert!(text.contains("Subagents never"), "{text}");
    }
}

#[test]
fn a_command_no_tool_serves_reads_as_the_mnem_command_in_either_voice() {
    use mnemosyne::core::Command;
    assert_eq!(Voice::Mcp.say(Command::Init), "mnem init");
    assert_eq!(Voice::Mcp.say(Command::Instructions), "mnem instructions");
    assert_eq!(cli().say(Command::Instructions), "mnem instructions");
}
