//! What an agent is taken for, from its environment and the directory it works in.

use std::path::Path;

use mnemosyne::identity::Identity;

fn find(vars: &[(&str, &str)], dir: Option<&Path>) -> Identity {
    let var = |name: &str| {
        let found = vars.iter().find(|(known, _)| *known == name);
        found.map(|(_, value)| (*value).to_owned())
    };
    Identity::find(var, dir)
}

#[test]
fn an_agent_is_known_by_the_variables_its_program_sets() {
    let claude = [
        ("CLAUDECODE", "1"),
        ("AI_AGENT", "claude-code_2-1-358_agent"),
        ("CLAUDE_CODE_SESSION_ID", "abc"),
    ];
    let found = find(&claude, None);
    assert_eq!(
        (found.agent.as_str(), found.session.as_str()),
        ("claude-code", "abc")
    );
    let codex = find(&[("CODEX_THREAD_ID", "t1")], None);
    assert_eq!(
        (codex.agent.as_str(), codex.session.as_str()),
        ("codex", "t1")
    );
    let other = find(&[("AI_AGENT", "newcomer/1.2")], None);
    assert_eq!(other.agent, "newcomer");
    assert_eq!(find(&[], None), Identity::default(), "a person at a shell");
}

#[test]
fn a_t3_thread_is_the_conversation_and_what_is_set_by_hand_wins() {
    let mut vars = vec![
        ("CLAUDECODE", "1"),
        ("CLAUDE_CODE_SESSION_ID", "abc"),
        ("T3CODE_THREAD_ID", "thread"),
    ];
    assert_eq!(find(&vars, None).session, "thread");
    vars.extend([
        ("MNEMOSYNE_AGENT", "reviewer"),
        ("MNEMOSYNE_PROJECT", "a project\n"),
        ("MNEMOSYNE_SESSION", "mine"),
    ]);
    let set = Identity {
        agent: "reviewer".to_owned(),
        project: "a-project".to_owned(),
        session: "mine".to_owned(),
    };
    assert_eq!(find(&vars, None), set, "and fits in a header");
}

#[test]
fn the_project_is_the_repository_a_directory_or_its_worktree_belongs_to() {
    let home = tempfile::tempdir().unwrap();
    let repo = home.path().join("coeus");
    let deep = repo.join("src/web");
    std::fs::create_dir_all(&deep).unwrap();
    assert_eq!(find(&[], Some(&deep)).project, "", "no repository");
    std::fs::create_dir_all(repo.join(".git/worktrees/fix")).unwrap();
    assert_eq!(find(&[], Some(&deep)).project, "coeus");

    let worktree = home.path().join("somewhere/fix");
    std::fs::create_dir_all(&worktree).unwrap();
    let link = format!("gitdir: {}\n", repo.join(".git/worktrees/fix").display());
    std::fs::write(worktree.join(".git"), link).unwrap();
    assert_eq!(find(&[], Some(&worktree)).project, "coeus");

    let submodule = repo.join("vendor/lib");
    std::fs::create_dir_all(&submodule).unwrap();
    std::fs::write(submodule.join(".git"), "gitdir: ../../.git/modules/lib\n").unwrap();
    assert_eq!(find(&[], Some(&submodule)).project, "lib");
}
