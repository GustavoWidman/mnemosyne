//! What `mnem` keeps on the machine it runs on, for when the server does not answer: the notes
//! it could not deliver, and the last document it read. Both hold memories, so only the user
//! may read them. It also keeps which chats have the memory off.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::{self, ErrorKind, Write};
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::api::{BankName, Note};

pub struct Local {
    dir: PathBuf,
}

impl Local {
    /// The files for `bank` on the server at `url`, under `state`.
    pub fn new(state: PathBuf, url: &str, bank: &BankName) -> Self {
        let host = url.split_once("://").map_or(url, |(_, host)| host);
        let host: String = host
            .chars()
            .map(|c| match c {
                'a'..='z' | 'A'..='Z' | '0'..='9' | '.' | '-' => c,
                _ => '_',
            })
            .collect();
        Self {
            dir: state.join("mnemosyne").join(host).join(bank.as_str()),
        }
    }

    /// Keeps `text`, the reply to a wake that asked for `what`.
    pub fn keep_wake(&self, what: &str, text: &str) -> io::Result<()> {
        let name = format!("{what}.txt");
        write(&self.dir.join("wake"), &name, text.as_bytes())
    }

    /// The last reply to a wake that asked for `what`, and when it was.
    pub fn wake(&self, what: &str) -> Option<(SystemTime, String)> {
        let path = self.dir.join("wake").join(format!("{what}.txt"));
        let at = fs::metadata(&path).and_then(|m| m.modified()).ok()?;
        Some((at, fs::read_to_string(path).ok()?))
    }

    /// Keeps `note` until it is delivered.
    pub fn keep_note(&self, note: &Note) -> io::Result<()> {
        let json = serde_json::to_vec(note).expect("a note is plain data");
        let name = format!("{}.json", note.request);
        write(&self.dir.join("outbox"), &name, &json)
    }

    /// The notes still to deliver, oldest first: their request ids are in time order.
    pub fn undelivered(&self) -> Vec<Note> {
        let Ok(entries) = fs::read_dir(self.dir.join("outbox")) else {
            return Vec::new();
        };
        let mut notes: Vec<Note> = entries
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                let json = path.extension().is_some_and(|kind| kind == "json");
                json.then(|| serde_json::from_slice(&fs::read(path).ok()?).ok())?
            })
            .collect();
        notes.sort_by_key(|note| note.request);
        notes
    }

    /// Drops a delivered note. Another `mnem` may have been first, which is as good.
    pub fn delivered(&self, note: &Note) {
        let name = format!("{}.json", note.request);
        let _ = fs::remove_file(self.dir.join("outbox").join(name));
    }
}

/// Whether one chat has the memory: it is off while the chat's file exists. The file is on disk
/// because an agent can forget what it was told when its context is summarized.
pub struct Switch {
    dir: PathBuf,
    name: String,
}

impl Switch {
    /// The switch of the chat `session`, under `state`. A chat has one for every server and bank.
    pub fn new(state: &Path, session: &str) -> Self {
        let plain = |c: char| match c {
            'a'..='z' | 'A'..='Z' | '0'..='9' | '-' => c,
            _ => '_',
        };
        Self {
            dir: state.join("mnemosyne").join("off"),
            name: session.chars().map(plain).collect(),
        }
    }

    pub fn is_off(&self) -> bool {
        self.dir.join(&self.name).is_file()
    }

    pub fn off(&self) -> io::Result<()> {
        write(&self.dir, &self.name, b"")
    }

    pub fn on(&self) -> io::Result<()> {
        match fs::remove_file(self.dir.join(&self.name)) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }
}

/// Writes a file whole, for the user alone: whoever reads it finds the old text or the new one.
fn write(dir: &Path, name: &str, bytes: &[u8]) -> io::Result<()> {
    DirBuilder::new().recursive(true).mode(0o700).create(dir)?;
    let draft = dir.join(format!(".{name}.{}", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&draft)?;
    file.write_all(bytes)?;
    fs::rename(draft, dir.join(name))
}
