use ext_git_adapter::LocalGitBackend;
use ext_git_contract::{GitAction, GitActionRequest, GitBackend};
use std::{path::Path, process::Command};

pub(super) fn git(root: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .current_dir(root)
        .args(args)
        .env("GIT_TERMINAL_PROMPT", "0")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{:?}: {}",
        args,
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8_lossy(&output.stdout).into_owned()
}
pub(super) fn setup() -> (tempfile::TempDir, LocalGitBackend) {
    let directory = tempfile::tempdir().unwrap();
    git(directory.path(), &["init", "-b", "main"]);
    git(directory.path(), &["config", "user.name", "Snowfairy Test"]);
    git(directory.path(), &["config", "core.autocrlf", "false"]);
    git(
        directory.path(),
        &["config", "user.email", "snowfairy@example.invalid"],
    );
    git(
        directory.path(),
        &[
            "config",
            "core.hooksPath",
            directory.path().join("no-hooks").to_str().unwrap(),
        ],
    );
    let backend = LocalGitBackend::new(
        directory.path().join(".test-state"),
        directory.path().join(".test-worktrees"),
    );
    (directory, backend)
}
pub(super) fn act(backend: &LocalGitBackend, root: &Path, action: GitAction) -> String {
    let expected_head = action
        .is_mutation()
        .then(|| backend.status(root).unwrap().head);
    backend
        .execute(
            root,
            GitActionRequest {
                action,
                expected_head,
            },
        )
        .unwrap()
        .output
}
pub(super) fn save(root: &Path, text: &str) {
    std::fs::write(root.join("note.txt"), text).unwrap();
}
pub(super) fn commit(backend: &LocalGitBackend, root: &Path, text: &str) {
    act(
        backend,
        root,
        GitAction::Stage {
            path: "note.txt".into(),
        },
    );
    act(
        backend,
        root,
        GitAction::Commit {
            message: text.into(),
        },
    );
}
