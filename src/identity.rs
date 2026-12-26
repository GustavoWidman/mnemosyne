//! What an agent says of itself: the program it is, the repository it works in and its
//! conversation. `mnem` reads it off the environment, so nobody has to configure anything.

use std::path::{Path, PathBuf};

/// Programs that mark the commands they run, by the variable that does.
const AGENTS: [(&str, &str); 5] = [
    ("CLAUDECODE", "claude-code"),
    ("CODEX_THREAD_ID", "codex"),
    ("GEMINI_CLI", "gemini-cli"),
    ("CURSOR_AGENT", "cursor"),
    ("OPENCODE", "opencode"),
];

/// The variables that hold a conversation's id. T3 Code's comes first: its thread outlives the
/// sessions of the program it runs.
const SESSIONS: [&str; 3] = [
    "T3CODE_THREAD_ID",
    "CLAUDE_CODE_SESSION_ID",
    "CODEX_THREAD_ID",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Identity {
    pub agent: String,
    pub project: String,
    pub session: String,
}

impl Identity {
    /// Who runs this process, by `var` and the directory it runs in. `MNEMOSYNE_AGENT`,
    /// `MNEMOSYNE_PROJECT` and `MNEMOSYNE_SESSION` win over what is found.
    pub fn find(var: impl Fn(&str) -> Option<String>, dir: Option<&Path>) -> Self {
        let set = |name: &str| var(name).filter(|value| !value.trim().is_empty());
        let known = || {
            let (_, name) = AGENTS.iter().find(|(mark, _)| set(mark).is_some())?;
            Some((*name).to_owned())
        };
        // `claude-code_2-1-358_agent`: the name, then what varies
        let generic = || Some(set("AI_AGENT")?.split(['_', '/']).next()?.to_owned());
        Self {
            agent: header(set("MNEMOSYNE_AGENT").or_else(known).or_else(generic)),
            project: header(set("MNEMOSYNE_PROJECT").or_else(|| project(dir?))),
            session: header(
                set("MNEMOSYNE_SESSION").or_else(|| SESSIONS.iter().find_map(|name| set(name))),
            ),
        }
    }
}

/// The name of the repository `dir` is in. A worktree goes by its repository's name, whatever
/// its own directory is called.
fn project(dir: &Path) -> Option<String> {
    let root = dir.ancestors().find(|dir| dir.join(".git").exists())?;
    let main = worktree_of(&root.join(".git")).unwrap_or_else(|| root.to_owned());
    Some(main.file_name()?.to_string_lossy().into_owned())
}

/// The repository a worktree's `.git` file points into: `gitdir: <it>/.git/worktrees/<name>`.
fn worktree_of(git: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(git).ok()?;
    let dir = Path::new(text.strip_prefix("gitdir:")?.trim());
    let worktrees = dir.parent()?;
    let git = worktrees.parent()?;
    let inside = worktrees.ends_with("worktrees") && git.ends_with(".git");
    inside.then(|| git.parent().map(Path::to_owned)).flatten()
}

/// `value` as an HTTP header carries it.
fn header(value: Option<String>) -> String {
    let value = value.unwrap_or_default();
    let plain = |c: char| if c.is_ascii_graphic() { c } else { '-' };
    value.trim().chars().map(plain).take(128).collect()
}
