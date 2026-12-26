//! An OptMem memory through the `mnem` command: import, wake and export, against the memory
//! OptMem itself built in tests/optmem; see tests/optmem/generate.py.

mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use common::{AGENT, Server, new_note, ok};

struct Mnem<'a> {
    server: &'a Server,
    home: PathBuf,
}

impl Mnem<'_> {
    fn run(&self, args: &[&str]) -> (bool, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_mnem"))
            .args(args)
            .env("MNEMOSYNE_URL", &self.server.url)
            .env("MNEMOSYNE_BANK", "imported")
            .env("MNEMOSYNE_TOKEN", &self.server.token)
            .env_remove("MNEMOSYNE_TOKEN_FILE")
            .env("HOME", &self.home)
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("XDG_STATE_HOME")
            .output()
            .unwrap();
        let text = if out.status.success() {
            out.stdout
        } else {
            out.stderr
        };
        (out.status.success(), String::from_utf8(text).unwrap())
    }

    fn ok(&self, args: &[&str]) -> String {
        let (ok, text) = self.run(args);
        assert!(ok, "mnem {args:?}: {text}");
        text
    }
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/optmem")
}

fn files(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                let bytes = std::fs::read(&path).unwrap();
                out.insert(path.strip_prefix(dir).unwrap().to_path_buf(), bytes);
            }
        }
    }
    out
}

#[test]
fn an_optmem_memory_imports_wakes_as_optmem_wakes_and_exports_byte_for_byte() {
    let server = Server::start(Duration::from_secs(120));
    let home = tempfile::tempdir().unwrap();
    let mnem = Mnem {
        server: &server,
        home: home.path().to_path_buf(),
    };
    let store = fixture().join("store");
    mnem.ok(&["init"]);
    mnem.ok(&["import", store.to_str().unwrap()]);

    let mut parts = Vec::new();
    let mut args = vec!["wake".to_owned()];
    loop {
        let text = mnem.ok(&args.iter().map(String::as_str).collect::<Vec<_>>());
        let lines: Vec<String> = text
            .lines()
            .filter(|line| line.starts_with('#'))
            .map(str::to_owned)
            .collect();
        parts.push(lines);
        let last = text.lines().last().unwrap();
        if !last.contains("Read on: ") {
            assert!(text.ends_with("End of memory.\n"), "{text}");
            break;
        }
        let words: Vec<&str> = last.split(' ').collect();
        args = vec!["wake".to_owned(), words[words.len() - 2].to_owned()];
        args.push(words[words.len() - 1].to_owned());
    }
    let optmem = std::fs::read_to_string(fixture().join("wake.txt")).unwrap();
    let expected: Vec<Vec<String>> = optmem
        .trim_end()
        .split("\n\n")
        .map(|part| part.lines().map(str::to_owned).collect())
        .collect();
    assert!(expected.len() > 2, "the fixture spans several parts");
    assert_eq!(parts, expected);

    let out = home.path().join("export");
    mnem.ok(&["export", "--optmem", out.to_str().unwrap()]);
    let (exported, original) = (files(&out), files(&store));
    assert_eq!(
        exported.keys().collect::<Vec<_>>(),
        original.keys().collect::<Vec<_>>()
    );
    for (path, bytes) in &original {
        assert!(exported[path] == *bytes, "{} differs", path.display());
    }
}

#[test]
fn an_export_imports_whole_with_who_wrote_what() {
    let server = Server::start(Duration::from_secs(120));
    let home = tempfile::tempdir().unwrap();
    let mnem = Mnem {
        server: &server,
        home: home.path().to_path_buf(),
    };
    mnem.ok(&["init"]);
    mnem.ok(&["import", fixture().join("store").to_str().unwrap()]);
    let writer = server.agent("imported", "coeus", "session-1");
    ok(writer.note(&new_note("written by an agent")).unwrap());
    let file = home.path().join("bank.json");
    mnem.ok(&["export", file.to_str().unwrap()]);

    let copy = server.client("copy");
    ok(copy.init().unwrap());
    let rows = mnemosyne::optmem::load(&file).unwrap();
    ok(copy.import(&rows).unwrap());
    let again = copy.export().unwrap().unwrap();
    assert_eq!(again.memories, rows.memories);
    assert_eq!(again.summaries, rows.summaries);
    assert_eq!(again.origins, rows.origins);
    let last = again.origins.last().unwrap();
    assert_eq!(
        (last.1.as_str(), last.3.as_str(), last.4.as_str()),
        (AGENT, "coeus", "session-1")
    );
    assert!(again.memories.last().unwrap().2.is_some(), "and when");
}

#[test]
fn an_optmem_export_wants_every_summary_before_the_last() {
    let server = Server::start(Duration::from_secs(120));
    let home = tempfile::tempdir().unwrap();
    let mnem = Mnem {
        server: &server,
        home: home.path().to_path_buf(),
    };
    mnem.ok(&["init"]);
    mnem.ok(&["import", fixture().join("store").to_str().unwrap()]);
    mnem.ok(&["forget", "2-3"]);
    let out = home.path().join("export");
    let (ok, text) = mnem.run(&["export", "--optmem", out.to_str().unwrap()]);
    assert!(!ok && text.contains("#2-3 has no summary"), "{text}");
}

#[test]
fn import_goes_only_into_an_empty_memory() {
    let server = Server::start(Duration::from_secs(120));
    let home = tempfile::tempdir().unwrap();
    let mnem = Mnem {
        server: &server,
        home: home.path().to_path_buf(),
    };
    let store = fixture().join("store");
    let store = store.to_str().unwrap();

    let (ok, _) = mnem.run(&["import", store]);
    assert!(!ok, "a missing memory refuses the import");
    mnem.ok(&["init"]);
    mnem.ok(&["note", "already here"]);
    let (ok, _) = mnem.run(&["import", store]);
    assert!(!ok, "a memory with a note refuses the import");
    let wake = mnem.ok(&["wake"]);
    assert!(
        wake.starts_with("#0 ") && wake.contains("already here"),
        "{wake}"
    );
    assert_eq!(wake.lines().filter(|l| l.starts_with('#')).count(), 1);
}
