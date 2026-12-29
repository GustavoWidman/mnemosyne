use mnemosyne::core::{
    Block, Date, Ending, Entry, Error, Gaps, InMemory, Knobs, Memory, MemoryId, Origin, Part,
    Query, Range, Recall, Refusal, Snapshot, View, Voice, attributed, cover,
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
    memory.memory_count().unwrap()
}

fn next_nap(memory: &InMemory) -> Option<Block> {
    Gaps::read(memory).unwrap().pending().next()
}

fn range(id: &str) -> Range {
    id.parse().unwrap()
}

fn summarize(memory: &mut InMemory, upto: u64, bytes: usize) {
    while let Some(next) = next_nap(memory) {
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

fn nothing() -> Result<Ending, std::convert::Infallible> {
    Ok(Ending::default())
}

fn prompt(prompt: Option<String>) -> Result<Ending, std::convert::Infallible> {
    Ok(Ending {
        prompt,
        ..Ending::default()
    })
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
    let ending = || prompt(Some("A prompt.".to_owned()));
    let whole = view(&memory, &knobs, &voice).wake(Part::All, ending);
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
        let next = next_nap(&memory);
        assert_eq!(next, Some(block("0-1")));
        let text = view
            .wake(Part::Number(1), || {
                prompt(next.map(|b| view.compression(b).unwrap()))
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
fn a_wake_that_has_to_fit_gets_coarser_and_keeps_the_newest_whole() {
    let mut memory = memories(1000, 200);
    summarize(&mut memory, 1000, 200);
    let (knobs, voice) = (Knobs::default(), cli());
    let view = view(&memory, &knobs, &voice);
    let whole = view.wake(Part::All, nothing).unwrap();
    for bytes in [2_000, 9_000, 15_000] {
        let text = view.wake(Part::Fit(bytes), nothing).unwrap();
        assert!(text.len() <= bytes, "{} of {bytes} bytes", text.len());
        assert!(text.len() > bytes / 2, "{} of {bytes} bytes", text.len());
        assert!(text.contains("\n#999 "), "the newest memory is whole");
        assert!(text.starts_with("#0-"), "and the oldest is still there");
    }
    assert_eq!(view.wake(Part::Fit(1 << 20), nothing).unwrap(), whole);
}

#[test]
fn a_wake_ends_with_the_projects_newest_memories_that_it_folded() {
    let mut memory = memories(64, 0);
    summarize(&mut memory, 64, 0);
    let knobs = Knobs {
        wake_lines: 8,
        ..Knobs::default()
    };
    let project = |ids: &[u64]| -> Vec<Memory> {
        let memories = ids.iter().map(|id| memory.memory(MemoryId(*id)).unwrap());
        memories.collect()
    };
    let wake = |ids: &[u64]| {
        let ending = || {
            Ok(Ending {
                project: Some(("coeus".to_owned(), project(ids))),
                prompt: None,
            })
        };
        let voice = cli();
        view(&memory, &knobs, &voice)
            .wake(Part::Number(1), ending)
            .unwrap()
    };
    let text = wake(&[3, 20, 63]);
    assert_eq!(text.matches("#63 ").count(), 1, "{text}");
    let end = "\nThe latest in coeus that the summaries above fold:\n\
               #3 2026-12-01 memory 3\n#20 2026-12-01 memory 20\nEnd of memory.";
    assert!(text.ends_with(end), "{text}");
    assert!(!wake(&[63]).contains("coeus"), "nothing was folded");
}

#[test]
fn zoom_opens_a_range_into_pieces_of_one_size() {
    let mut memory = memories(70, 0);
    summarize(&mut memory, 70, 0);
    let (knobs, voice) = (Knobs::default(), cli());
    let view = view(&memory, &knobs, &voice);
    let opened = |id: &str| -> Vec<String> {
        let text = view.zoom(range(id)).unwrap();
        let ids = text.lines().map(|line| line.split(' ').next().unwrap());
        ids.map(str::to_owned).collect()
    };
    let fours: Vec<String> = (0..16)
        .map(|i| format!("#{}-{}", i * 4, i * 4 + 3))
        .collect();
    assert_eq!(opened("0-63"), fours);
    assert_eq!(opened("6-7"), ["#6", "#7"]);
    assert_eq!(opened("9-11"), ["#9", "#10", "#11"], "any run opens");
    let around: Vec<String> = (16..32).map(|i| format!("#{i}")).collect();
    assert_eq!(opened("20"), around, "one memory opens as those around it");
    let last: Vec<String> = (64..70).map(|i| format!("#{i}")).collect();
    assert_eq!(opened("64-127"), last, "what is not there yet is left out");
    assert_eq!(
        view.zoom(range("72-79")),
        Err(Error::Refused(Refusal::Outside {
            range: range("72-79"),
            len: 70
        }))
    );
}

#[test]
fn zoom_names_the_command_that_opens_a_block_with_no_summary() {
    let mut memory = memories(64, 0);
    summarize(&mut memory, 64, 0);
    memory.forget(block("4-7"));
    let (knobs, voice) = (Knobs::default(), cli());
    let text = view(&memory, &knobs, &voice).zoom(range("0-63")).unwrap();
    assert_eq!(
        text.lines().nth(1).unwrap(),
        "#4-7 has no summary yet. Open it: mnem zoom 4-7"
    );
}

#[test]
fn every_refusal_ends_with_a_command_in_both_voices() {
    let refusals = [
        Refusal::Future { mark: 9, now: 3 },
        Refusal::NoPart { part: 4, parts: 2 },
        Refusal::Outside {
            range: range("8-15"),
            len: 3,
        },
        Refusal::Incomplete {
            block: block("2-3"),
            len: 3,
        },
        Refusal::Saved {
            block: block("0-1"),
        },
        Refusal::Early {
            block: block("0-3"),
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
    let next = next_nap(&memory);
    let text = view(&memory, &knobs, &cli())
        .noted(id, 1, None, next)
        .unwrap();
    assert!(text.starts_with("Saved as #1.\n\nCompress #0-1"));
    assert_eq!(last_line(&text), "Save it: mnem nap 0-1 \"<one line>\"");

    memory.save(block("0-1"), entry("pair")).unwrap();
    let next = next_nap(&memory);
    let text = view(&memory, &knobs, &Voice::Mcp)
        .saved(block("0-1"), next)
        .unwrap();
    assert_eq!(
        text,
        "Saved the summary of #0-1.\n\nNothing left to compress."
    );
}

fn recall(texts: &[&str], terms: &[&str], limit: Option<usize>, knobs: &Knobs) -> String {
    let run = |recall: &mut Recall| {
        for (id, text) in texts.iter().enumerate() {
            recall.offer(&format!("#{id} 2026-12-01 {text}"));
        }
    };
    let mut recall = Recall::new(Query::new(terms), limit, knobs);
    run(&mut recall);
    if let Some(mut words) = recall.reword() {
        run(&mut words);
        recall = words;
    }
    recall.render(&cli())
}

const TEXTS: [&str; 5] = [
    "the nightly backup of oracle-1 goes to lab",
    "phoebe pages when a backup fails",
    "Oracle-1 runs its own kernel",
    "oracle-2 keeps the mail",
    "a (strange) line",
];

fn found(terms: &[&str]) -> String {
    recall(&TEXTS, terms, None, &Knobs::default())
}

#[test]
fn recall_wants_every_term_in_any_order_and_any_case() {
    assert_eq!(
        found(&["BACKUP"]),
        "#0 2026-12-01 the nightly backup of oracle-1 goes to lab\n\
         #1 2026-12-01 phoebe pages when a backup fails\n2 matches."
    );
    assert_eq!(
        found(&["lab", "backup"]),
        "#0 2026-12-01 the nightly backup of oracle-1 goes to lab\n1 match."
    );
    assert_eq!(
        found(&["^#3 "]),
        "#3 2026-12-01 oracle-2 keeps the mail\n1 match.",
        "the id and the date are part of the line"
    );
    assert_eq!(found(&["nothing"]), "No memory matches.");
}

#[test]
fn recall_tries_the_words_of_a_phrase_nothing_holds_as_written() {
    assert_eq!(
        found(&["oracle-1 backup"]),
        "No memory matches \"oracle-1 backup\" as written. These match every word:\n\
         #0 2026-12-01 the nightly backup of oracle-1 goes to lab\n1 match."
    );
    assert!(
        found(&["own kernel"]).starts_with("#2 "),
        "a phrase that is there"
    );
}

#[test]
fn recall_falls_back_to_the_memories_that_match_most() {
    assert_eq!(
        found(&["oracle", "backup", "tape"]),
        "No memory matches all of \"oracle\", \"backup\", \"tape\". These match 2 of the 3:\n\
         #0 2026-12-01 the nightly backup of oracle-1 goes to lab\n1 match."
    );
    assert_eq!(
        found(&["kernel", "tape", "robot"]),
        "No memory matches.",
        "one of three words says too little"
    );
}

#[test]
fn recall_searches_for_what_is_no_regex_as_plain_text() {
    assert_eq!(
        found(&["(strange"]),
        "\"(strange\" is not a valid regex, so it was searched for as plain text.\n\
         #4 2026-12-01 a (strange) line\n1 match."
    );
}

#[test]
fn recall_keeps_the_newest_matches_that_fit() {
    let texts: Vec<String> = (0..12).map(|i| format!("memory {i}")).collect();
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let knobs = Knobs {
        part_bytes: 75,
        ..Knobs::default()
    };
    let expected = "#9 2026-12-01 memory 9\n#10 2026-12-01 memory 10\n#11 2026-12-01 memory 11\n\
                    The newest 3 of 12 matches. Narrow it with another word: mnem recall <words>";
    assert_eq!(recall(&texts, &["memory"], None, &knobs), expected);
    assert_eq!(
        recall(&texts, &["memory"], Some(3), &Knobs::default()),
        expected
    );
    assert_eq!(
        recall(&texts, &[], Some(3), &Knobs::default()),
        expected,
        "no words match everything"
    );
}

#[test]
fn memories_read_under_whoever_wrote_them() {
    let origin = |agent: &str, node: &str, project: &str| Origin {
        node: node.to_owned(),
        agent: agent.to_owned(),
        project: project.to_owned(),
        session: "s".to_owned(),
    };
    let source = memories(4, 0);
    let memory = |id| source.memory(MemoryId(id)).unwrap();
    let written = [
        (origin("claude-code", "altar", "coeus"), memory(0)),
        (origin("claude-code", "altar", "coeus"), memory(1)),
        (origin("codex", "lab", ""), memory(2)),
        (origin("", "phone", ""), memory(3)),
    ];
    let (text, shown) = attributed(&written, &Knobs::default());
    assert_eq!(shown, 4);
    assert_eq!(
        text,
        "claude-code on altar in coeus:\n#0 2026-12-01 memory 0\n#1 2026-12-01 memory 1\n\
         codex on lab:\n#2 2026-12-01 memory 2\nphone:\n#3 2026-12-01 memory 3\n"
    );
    let knobs = Knobs {
        part_lines: 1,
        ..Knobs::default()
    };
    let (text, shown) = attributed(&written, &knobs);
    assert_eq!(
        (text.as_str(), shown),
        ("phone:\n#3 2026-12-01 memory 3\n", 1)
    );
}

#[test]
fn the_instructions_name_each_command_in_the_voice_they_are_read_in() {
    let cli = mnemosyne::core::instructions(&cli());
    for command in [
        "mnem wake",
        "mnem off",
        "mnem note \"<one line>\"",
        "mnem note - <<'EOF'",
        "mnem news",
        "mnem recall",
        "mnem zoom 0-15",
    ] {
        assert!(cli.contains(command), "{command} missing from:\n{cli}");
    }
    let mcp = mnemosyne::core::instructions(&Voice::Mcp);
    for call in [
        "wake()",
        "note(text=",
        "news()",
        "recall(query=",
        "zoom(range=\"0-15\")",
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
