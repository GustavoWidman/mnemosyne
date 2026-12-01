//! What `mnem` prints for the commands that do more than pass a reply through.

mod common;

use std::process::Command;
use std::time::Duration;

use common::{Server, ok};
use mnemosyne::core::{Voice, instructions};
use uuid::Uuid;

const MNEM: &str = env!("CARGO_BIN_EXE_mnem");

/// Runs `mnem` against `server`'s bank `bank` with its token and an empty home, and returns
/// whether it succeeded and what it printed on stdout.
fn mnem(server: Option<&Server>, args: &[&str]) -> (bool, String) {
    let home = tempfile::tempdir().unwrap();
    let mut command = Command::new(MNEM);
    command
        .args(args)
        .env("HOME", home.path())
        .env("MNEMOSYNE_BANK", "bank")
        .env_remove("XDG_CONFIG_HOME")
        .env_remove("MNEMOSYNE_TOKEN_FILE");
    match server {
        Some(server) => command
            .env("MNEMOSYNE_URL", &server.url)
            .env("MNEMOSYNE_TOKEN", &server.token),
        None => command
            .env("MNEMOSYNE_URL", "http://127.0.0.1:9")
            .env_remove("MNEMOSYNE_TOKEN"),
    };
    let out = command.output().unwrap();
    (out.status.success(), String::from_utf8(out.stdout).unwrap())
}

#[test]
fn instructions_print_in_the_cli_voice_with_no_server() {
    let (ok, text) = mnem(None, &["instructions"]);
    assert!(ok, "{text}");
    let voice = Voice::Cli {
        program: MNEM.to_owned(),
    };
    assert_eq!(text, format!("{}\n", instructions(&voice)));
    assert!(text.contains(&format!("{MNEM} wake")), "{text}");
}

#[test]
fn init_points_at_the_instructions() {
    let server = Server::start(Duration::ZERO);
    for _ in 0..2 {
        let (ok, text) = mnem(Some(&server), &["init"]);
        assert!(ok, "{text}");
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
        ok(client
            .note(&format!("memory {n}"), "2026-12-01", Uuid::now_v7())
            .unwrap());
    }
    ok(client.config(&["part_lines=2".to_owned()]).unwrap());
    let (_, first) = mnem(Some(&server), &["wake"]);
    assert!(first.contains("part 1 of 3"), "{first}");

    let (ok, text) = mnem(Some(&server), &["wake", "--all"]);
    assert!(ok, "{text}");
    let lines: Vec<&str> = text.lines().collect();
    let memories: Vec<String> = (0..5)
        .map(|n| format!("#{n} 2026-12-01 memory {n}"))
        .collect();
    assert_eq!(lines[..5], memories);
    assert_eq!(lines[5], "End of memory.");
    assert!(!text.contains("Part "), "{text}");

    let (ok, _) = mnem(Some(&server), &["wake", "--all", "2"]);
    assert!(!ok, "--all takes no part");
}
