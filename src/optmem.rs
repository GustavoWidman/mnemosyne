//! OptMem's memory directory, read for import and written for export.
//!
//! The directory holds `LOG.txt`, one fixed-width record per memory (`#<id> <date> <text>`,
//! padded with spaces to [`LOG_RECORD`] bytes, the last of them a newline, record `i` at byte
//! `i * LOG_RECORD`); `TREE/<size>`, one [`TREE_RECORD`]-byte record per summary of that size,
//! record `k` for the block starting at `k * size`; and `config`, `NAME = VALUE` lines with
//! `#` comments that override the default knobs.

use std::fs;
use std::io;
use std::path::Path;

use crate::api::{Dump, DumpMemory, DumpSummary};
use crate::core::{Block, Knob, Knobs};

pub const LOG_RECORD: usize = 320;
pub const TREE_RECORD: usize = 288;

/// The knobs by the names OptMem's `config` gives them.
const NAMES: [(&str, Knob); 4] = [
    ("WAKE_LINES", Knob::WakeLines),
    ("ENTRY_CHARS", Knob::EntryBytes),
    ("PART_CHARS", Knob::PartBytes),
    ("PART_LINES", Knob::PartLines),
];

/// Reads the memory in `dir`. A trailing partial record, left by a write that never
/// finished, is not a memory and is skipped, as OptMem itself does.
pub fn read(dir: &Path) -> Result<Dump, String> {
    let log = dir.join("LOG.txt");
    let log = fs::read(&log).map_err(|error| match error.kind() {
        io::ErrorKind::NotFound => format!(
            "{} holds no LOG.txt, so it is not an OptMem memory.",
            dir.display()
        ),
        _ => format!("{}: {error}", log.display()),
    })?;
    let memories = log
        .as_chunks::<LOG_RECORD>()
        .0
        .iter()
        .enumerate()
        .map(|(id, record)| memory(id, record))
        .collect::<Result<_, _>>()?;
    Ok(Dump {
        knobs: knobs(dir)?,
        memories,
        summaries: summaries(dir)?,
    })
}

fn memory(id: usize, record: &[u8]) -> Result<DumpMemory, String> {
    let bad = |why: &str| format!("LOG.txt record {id} {why}.");
    let line = std::str::from_utf8(record)
        .map_err(|_| bad("is not UTF-8"))?
        .trim_end();
    let rest = line
        .strip_prefix(&format!("#{id} "))
        .ok_or_else(|| bad(&format!("does not start with #{id}")))?;
    let (date, text) = rest
        .split_once(' ')
        .ok_or_else(|| bad("has no text after its date"))?;
    Ok(DumpMemory {
        date: date.to_owned(),
        text: text.to_owned(),
    })
}

fn summaries(dir: &Path) -> Result<Vec<DumpSummary>, String> {
    let tree = dir.join("TREE");
    let entries = match fs::read_dir(&tree) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => return Err(format!("{}: {error}", tree.display())),
    };
    let mut levels = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("{}: {error}", tree.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let size = name
            .parse::<u64>()
            .ok()
            .filter(|size| Block::new(0, *size).is_ok())
            .ok_or_else(|| format!("TREE/{name} is not a level of the tree."))?;
        let records = fs::read(entry.path()).map_err(|error| format!("TREE/{name}: {error}"))?;
        levels.push((size, records));
    }
    levels.sort();
    let mut out = Vec::new();
    for (size, records) in levels {
        for (index, record) in records.as_chunks::<TREE_RECORD>().0.iter().enumerate() {
            let block = Block::new(index as u64 * size, size).expect("an aligned block");
            let text = std::str::from_utf8(record)
                .map_err(|_| format!("The summary of #{block} is not UTF-8."))?
                .trim_end();
            if text.is_empty() {
                return Err(format!(
                    "The summary of #{block} is blank. Forget it in OptMem, then import."
                ));
            }
            out.push(DumpSummary {
                block: block.to_string(),
                text: text.to_owned(),
            });
        }
    }
    Ok(out)
}

fn knobs(dir: &Path) -> Result<Knobs, String> {
    let path = dir.join("config");
    let mut knobs = Knobs::default();
    let config = match fs::read_to_string(&path) {
        Ok(config) => config,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(knobs),
        Err(error) => return Err(format!("{}: {error}", path.display())),
    };
    for (n, line) in config.lines().enumerate() {
        let setting = line.split('#').next().unwrap_or_default().trim();
        let Some((name, value)) = setting.split_once('=') else {
            continue;
        };
        let name = name.trim().to_ascii_uppercase();
        let (_, knob) = NAMES
            .iter()
            .find(|(optmem, _)| *optmem == name)
            .ok_or_else(|| format!("config line {}: {name} is not a knob.", n + 1))?;
        knobs
            .set(*knob, value)
            .map_err(|error| format!("config line {}: {error}", n + 1))?;
    }
    Ok(knobs)
}

/// Writes `dump` as an OptMem memory into `dir`, which must be missing or empty.
pub fn write(dir: &Path, dump: &Dump) -> Result<(), String> {
    let fail = |error: io::Error| format!("{}: {error}", dir.display());
    if fs::read_dir(dir).is_ok_and(|mut entries| entries.next().is_some()) {
        return Err(format!(
            "{} is not empty. Export into a new directory.",
            dir.display()
        ));
    }
    fs::create_dir_all(dir.join("TREE")).map_err(fail)?;

    let mut log = Vec::with_capacity(dump.memories.len() * LOG_RECORD);
    for (id, memory) in dump.memories.iter().enumerate() {
        let line = format!("#{id} {} {}", memory.date, memory.text);
        pad(&mut log, &line, LOG_RECORD).map_err(|why| format!("Memory #{id} {why}"))?;
    }
    fs::write(dir.join("LOG.txt"), log).map_err(fail)?;

    let mut levels: Vec<(u64, Vec<u8>)> = Vec::new();
    for summary in &dump.summaries {
        let block: Block = summary.block.parse().map_err(|error| format!("{error}"))?;
        if levels.last().is_none_or(|(size, _)| *size != block.size()) {
            levels.push((block.size(), Vec::new()));
        }
        let (_, records) = levels.last_mut().expect("a level");
        if block.index() != (records.len() / TREE_RECORD) as u64 {
            return Err(format!(
                "The summaries are out of order at #{block}; export again."
            ));
        }
        pad(records, &summary.text, TREE_RECORD)
            .map_err(|why| format!("The summary of #{block} {why}"))?;
    }
    for (size, records) in levels {
        fs::write(dir.join("TREE").join(size.to_string()), records).map_err(fail)?;
    }

    let mut config = String::from(
        "# The knobs of the mnemosyne memory this was exported from.\n\
         # OptMem reads each NAME = VALUE line and ignores what follows a #.\n",
    );
    for (name, knob) in NAMES {
        config.push_str(&format!("{name} = {}\n", dump.knobs.get(knob)));
    }
    fs::write(dir.join("config"), config).map_err(fail)
}

/// Appends `line` padded with spaces to `width` bytes, the last of them a newline.
fn pad(out: &mut Vec<u8>, line: &str, width: usize) -> Result<(), String> {
    if line.len() >= width {
        return Err(format!(
            "takes {} bytes, more than a record holds.",
            line.len()
        ));
    }
    out.extend_from_slice(line.as_bytes());
    out.resize(out.len() + width - 1 - line.len(), b' ');
    out.push(b'\n');
    Ok(())
}
