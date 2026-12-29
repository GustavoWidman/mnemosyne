//! What `mnem` does on its own machine: the commands it understands, and what it keeps there
//! while the server is away.

mod common;

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

use common::{Server, note, ok, wake};
use mnemosyne::core::{Voice, instructions};

const MNEM: &str = env!("CARGO_BIN_EXE_mnem");

/// An address nothing listens on.
const NOWHERE: &str = "http://127.0.0.1:9";

/// One machine: `mnem` with a home of its own.
struct Machine {
    home: tempfile::TempDir,
    url: String,
    token: String,
}

struct Output {
    ok: bool,
    out: String,
    err: String,
}

impl Machine {
    fn new(server: &Server) -> Self {
        Self {
            home: tempfile::tempdir().unwrap(),
            url: server.url.clone(),
            token: server.token.clone(),
        }
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(MNEM);
        command
            .args(args)
            .env_clear()
            .env("HOME", self.home.path())
            .env("MNEMOSYNE_BANK", "bank")
            .env("MNEMOSYNE_URL", &self.url)
            .env("MNEMOSYNE_TOKEN", &self.token)
            .current_dir(self.home.path());
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.finish(self.command(args))
    }

    fn finish(&self, mut command: Command) -> Output {
        let done = command.output().unwrap();
        Output {
            ok: done.status.success(),
            out: String::from_utf8(done.stdout).unwrap(),
            err: String::from_utf8(done.stderr).unwrap(),
        }
    }

    /// Runs `mnem` in the chat `session`.
    fn chat(&self, session: &str, args: &[&str]) -> Output {
        let mut command = self.command(args);
        command.env("MNEMOSYNE_SESSION", session);
        self.finish(command)
    }

    /// Makes what was kept for the server at `NOWHERE` wait for `server`, as if that had been
    /// the one away.
    fn comes_back(&self, server: &Server) {
        let from = self.home.path().join(".local/state/mnemosyne/127.0.0.1_9");
        let address = server.url.strip_prefix("http://").unwrap();
        let to = from.with_file_name(address.replace(':', "_"));
        let _ = std::fs::remove_dir_all(&to);
        std::fs::rename(&from, &to).unwrap();
    }

    fn say(&self, args: &[&str]) -> String {
        let done = self.run(args);
        assert!(done.ok, "mnem {args:?}: {}", done.err);
        done.out
    }

    /// Every file this machine keeps, by its path under the bank's directory.
    fn kept(&self) -> Vec<PathBuf> {
        let mut files = Vec::new();
        let mut dirs = vec![self.home.path().join(".local/state")];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(dir).into_iter().flatten() {
                let path = entry.unwrap().path();
                match path.is_dir() {
                    true => dirs.push(path),
                    false => files.push(path),
                }
            }
        }
        files
    }

    fn undelivered(&self) -> usize {
        let kept = self.kept();
        let notes = kept.iter().filter(|path| path.ends_with_json());
        notes.count()
    }
}

trait Json {
    fn ends_with_json(&self) -> bool;
}

impl Json for PathBuf {
    fn ends_with_json(&self) -> bool {
        self.extension().is_some_and(|kind| kind == "json")
    }
}

/// Whether nobody but the user may read `path`.
fn private(path: &PathBuf) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o077 == 0
}

const REFUSED: &str = "mnem: Memory is off in this chat, because the user turned it off.";

#[test]
fn instructions_print_in_the_cli_voice_with_no_server() {
    let done = Command::new(MNEM).arg("instructions").output().unwrap();
    let text = String::from_utf8(done.stdout).unwrap();
    let voice = Voice::Cli {
        program: MNEM.to_owned(),
    };
    assert_eq!(text, format!("{}\n", instructions(&voice)));
}

#[test]
fn init_points_at_the_instructions() {
    let server = Server::start(Duration::ZERO);
    let machine = Machine::new(&server);
    for _ in 0..2 {
        let text = machine.say(&["init"]);
        let last = text.lines().last().unwrap();
        assert!(last.ends_with(&format!(": {MNEM} instructions")), "{text}");
    }
}

#[test]
fn wake_all_prints_every_part_with_no_footer_between_them() {
    let server = Server::start(Duration::from_secs(60));
    let client = server.client("bank");
    ok(client.init().unwrap());
    for n in 0..5 {
        note(&client, &format!("memory {n}"));
    }
    ok(client.config(&["part_lines=2".to_owned()]).unwrap());
    let machine = Machine::new(&server);
    assert!(machine.say(&["wake"]).contains("part 1 of 3"));

    let text = machine.say(&["wake", "--all"]);
    let memories = text.lines().filter(|line| line.starts_with('#')).count();
    assert_eq!(memories, 5);
    assert_eq!(text.lines().last(), Some("End of memory."));
    assert!(!text.contains("Part "), "{text}");
    assert!(
        !machine.run(&["wake", "--all", "2"]).ok,
        "--all takes no part"
    );
}

#[test]
fn a_note_takes_several_lines_from_its_arguments_or_from_stdin() {
    let server = Server::start(Duration::ZERO);
    let machine = Machine::new(&server);
    machine.say(&["init"]);
    let saved = machine.say(&["note", "one", "- two"]);
    assert!(saved.starts_with("Saved as #0 and #1."), "{saved}");

    let mut child = machine
        .command(&["note", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let text = "it's `quoted` for $HOME\n\n  and a second\n";
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    let saved = String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap();
    assert!(saved.starts_with("Saved as #2 and #3."), "{saved}");
    let read = wake(&server.client("bank"));
    assert!(read.contains(" it's `quoted` for $HOME\n"), "{read}");
}

#[test]
fn a_nap_takes_its_summary_from_stdin_on_a_dash() {
    let server = Server::start(Duration::ZERO);
    let machine = Machine::new(&server);
    machine.say(&["init"]);
    machine.say(&["note", "the cache is on lab", "the mail is on oracle-2"]);

    let mut child = machine
        .command(&["nap", "0-1", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let text = "lab's cache, `mail` on oracle-2 for $HOME\n";
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    let saved = String::from_utf8(child.wait_with_output().unwrap().stdout).unwrap();
    assert!(saved.contains("#0-1"), "{saved}");
    let rows = server.client("bank").export().unwrap().unwrap();
    let summary = rows.summaries.iter().find(|row| (row.0, row.1) == (0, 2));
    assert_eq!(
        summary.and_then(|row| row.4.as_deref()),
        Some("lab's cache, `mail` on oracle-2 for $HOME")
    );
}

#[test]
fn recall_takes_words_and_the_flags_grep_would_want() {
    let server = Server::start(Duration::ZERO);
    let machine = Machine::new(&server);
    machine.say(&["init"]);
    machine.say(&["note", "the cache is on lab", "the mail is on oracle-2"]);
    for args in [
        &["recall", "lab", "cache"][..],
        &["recall", "-i", "CACHE"],
        &["search", "-iE", "ca(ch|sh)e"],
        &["grep", "on", "-n1", "--until", "0"],
    ] {
        let found = machine.say(args);
        assert!(found.starts_with("#0 "), "{args:?}: {found}");
        assert!(found.ends_with("1 match.\n"), "{args:?}: {found}");
    }
}

#[test]
fn a_note_waits_on_the_machine_until_the_server_is_back() {
    let server = Server::start(Duration::ZERO);
    let machine = Machine::new(&server);
    machine.say(&["init"]);
    let away = |args: &[&str]| {
        // the same machine and bank, while nothing answers at the server's address
        let config = machine.home.path().join(".config/mnemosyne");
        std::fs::create_dir_all(&config).unwrap();
        let mut command = machine.command(args);
        command.env("MNEMOSYNE_URL", NOWHERE);
        machine.finish(command)
    };
    for text in ["first", "second"] {
        let kept = away(&["note", text]);
        assert!(kept.ok, "{}", kept.err);
        assert!(kept.out.contains("kept on this machine"), "{}", kept.out);
    }
    let long = away(&["note", &"x".repeat(281)]);
    assert!(!long.ok, "a note no server would take is refused at once");
    assert_eq!(machine.undelivered(), 2);
    let other = away(&["recall", "first"]);
    assert!(
        !other.ok && other.err.contains("does not answer"),
        "{}",
        other.err
    );

    machine.comes_back(&server);
    let back = machine.run(&["recall", "first"]);
    assert!(back.out.contains("#0 "), "{}", back.out);
    assert!(back.err.contains("Delivered 2 notes"), "{}", back.err);
    assert_eq!(machine.undelivered(), 0);
    let rows = server.client("bank").export().unwrap().unwrap();
    let texts: Vec<&str> = rows.memories.iter().map(|row| row.4.as_str()).collect();
    assert_eq!(texts, ["first", "second"], "in the order they were written");
}

#[test]
fn wake_reads_the_last_document_while_the_server_is_away() {
    let server = Server::start(Duration::ZERO);
    let mut machine = Machine::new(&server);
    machine.say(&["init"]);
    machine.say(&["note", "remember this"]);
    let live = machine.say(&["wake"]);
    drop(server);
    let kept = machine.say(&["wake"]);
    assert!(kept.contains("does not answer"), "{kept}");
    assert!(kept.contains("less than an hour ago"), "{kept}");
    assert!(kept.ends_with(&live), "{kept}");

    let files = machine.kept();
    assert!(!files.is_empty() && files.iter().all(private), "{files:?}");
    machine.url = NOWHERE.to_owned();
    let never = machine.run(&["wake"]);
    assert!(
        !never.ok,
        "nothing was read from there before: {}",
        never.out
    );
}

#[test]
fn status_says_how_fast_the_server_answers() {
    let server = Server::start(Duration::ZERO);
    let machine = Machine::new(&server);
    machine.say(&["init"]);
    let text = machine.say(&["status"]);
    let first = text.lines().next().unwrap();
    assert!(
        first.starts_with(&server.url) && first.ends_with(" ms."),
        "{text}"
    );
}

#[test]
fn a_chat_with_the_memory_off_reads_and_saves_nothing_until_it_is_on() {
    let server = Server::start(Duration::ZERO);
    let mut machine = Machine::new(&server);
    machine.say(&["init"]);
    machine.say(&["note", "from before"]);
    assert!(machine.chat("quiet", &["off"]).ok);

    let refused = |machine: &Machine, args: &[&str]| {
        let done = machine.chat("quiet", args);
        assert!(!done.ok && done.out.is_empty(), "{args:?}: {}", done.out);
        assert!(done.err.starts_with(REFUSED), "{args:?}: {}", done.err);
        assert!(done.err.contains(&format!("{MNEM} on")), "{}", done.err);
    };
    for args in [
        &["wake"][..],
        &["note", "a secret"],
        &["news"],
        &["recall", "before"],
        &["zoom", "0"],
        &["nap"],
        &["status"],
    ] {
        refused(&machine, args);
    }
    let rows = server.client("bank").export().unwrap().unwrap();
    assert_eq!(rows.memories.len(), 1);
    let other = machine.chat("other", &["wake"]);
    assert!(other.out.contains("from before"), "{}", other.err);

    machine.url = NOWHERE.to_owned();
    refused(&machine, &["wake"]);
    refused(&machine, &["note", "a secret"]);
    assert_eq!(machine.undelivered(), 0);
    assert!(machine.chat("quiet", &["instructions"]).ok);
    assert!(machine.chat("quiet", &["on"]).ok);

    machine.url = server.url.clone();
    let back = machine.chat("quiet", &["wake"]);
    assert!(back.out.contains("from before"), "{}", back.err);
}

#[test]
fn a_chat_with_the_memory_off_leaves_kept_notes_to_the_others() {
    let server = Server::start(Duration::ZERO);
    let mut machine = Machine::new(&server);
    machine.say(&["init"]);
    machine.url = NOWHERE.to_owned();
    machine.say(&["note", "kept"]);
    machine.url = server.url.clone();
    machine.comes_back(&server);

    assert!(machine.chat("quiet", &["off"]).ok);
    assert!(!machine.chat("quiet", &["news"]).ok);
    assert_eq!(machine.undelivered(), 1);
    let other = machine.chat("other", &["wake"]);
    assert!(other.err.contains("Delivered 1 note"), "{}", other.err);
    assert!(other.out.contains("kept"), "{}", other.out);
    assert_eq!(machine.undelivered(), 0);
}

#[test]
fn the_switch_is_one_private_file_for_each_chat_that_has_an_id() {
    let machine = Machine {
        home: tempfile::tempdir().unwrap(),
        url: NOWHERE.to_owned(),
        token: String::new(),
    };
    for turn in ["off", "on"] {
        let nobody = machine.run(&[turn]);
        assert!(!nobody.ok, "{}", nobody.out);
        assert!(nobody.err.contains("MNEMOSYNE_SESSION"), "{}", nobody.err);
    }

    let session = "../../up/and.away";
    for _ in 0..2 {
        let off = machine.chat(session, &["off"]);
        assert!(off.ok, "{}", off.err);
        let files = machine.kept();
        let folder = machine.home.path().join(".local/state/mnemosyne/off");
        assert_eq!(files.len(), 1, "{files:?}");
        assert_eq!(files[0].parent(), Some(folder.as_path()));
        assert!(private(&files[0]) && private(&folder));
    }
    assert!(machine.chat(session, &["wake"]).err.starts_with(REFUSED));
    for _ in 0..2 {
        let on = machine.chat(session, &["on"]);
        assert!(on.ok, "{}", on.err);
        assert!(on.out.ends_with(&format!(": {MNEM} wake\n")), "{}", on.out);
    }
    assert!(machine.kept().is_empty());
}
