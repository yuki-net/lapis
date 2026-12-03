use std::{fs, path::Path, process::Command};

use ext_git_contract::{ChangeKind, GitBackend, GitErrorKind, WorktreeState};

use super::*;
use crate::support::git_command;

#[test]
fn git_command_clears_repository_location_environment() {
    let command = git_command(Path::new("."), &["status"]);
    let removed = command
        .get_envs()
        .filter(|(_, value)| value.is_none())
        .map(|(key, _)| key.to_string_lossy().into_owned())
        .collect::<std::collections::HashSet<_>>();
    for name in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_COMMON_DIR",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
        "GIT_ALTERNATE_OBJECT_DIRECTORIES",
        "GIT_PREFIX",
    ] {
        assert!(removed.contains(name), "{name} must be removed");
    }
}

#[test]
fn git_worktree_diff_import_conflict_and_discard() {
    let directory = tempfile::tempdir().unwrap();
    let repository = directory.path().join("repo");
    fs::create_dir_all(&repository).unwrap();
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .arg("-C")
            .arg(&repository)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "snowfairy@example.invalid"]);
    git(&["config", "user.name", "Snowfairy Test"]);
    fs::write(repository.join("note.txt"), "base\n").unwrap();
    git(&["add", "note.txt"]);
    git(&["commit", "-q", "-m", "base"]);

    let backend = LocalGitBackend::new(
        directory.path().join("state"),
        directory.path().join("worktrees"),
    );
    assert!(backend.status(&repository).unwrap().files.is_empty());
    let task = protocol_types::editor_core::TaskId::new("task-git-1");
    let worktree = backend.create_worktree(&repository, &task).unwrap();
    fs::write(worktree.path.join("note.txt"), "base\nworktree\n").unwrap();
    let status = backend.status(&worktree.path).unwrap();
    assert_eq!(status.files.len(), 1);
    let diff = backend.diff(&worktree.path, Path::new("note.txt")).unwrap();
    assert_eq!(diff.additions, 1);
    backend
        .import_file(&worktree, Path::new("note.txt"))
        .unwrap();
    assert_eq!(
        fs::read_to_string(repository.join("note.txt")).unwrap(),
        "base\nworktree\n"
    );

    let task2 = protocol_types::editor_core::TaskId::new("task-git-2");
    let worktree2 = backend.create_worktree(&repository, &task2).unwrap();
    fs::write(worktree2.path.join("note.txt"), "other\n").unwrap();
    let conflict = backend
        .import_file(&worktree2, Path::new("note.txt"))
        .unwrap_err();
    assert_eq!(conflict.kind(), GitErrorKind::Conflict);

    for (index, tree) in [&worktree, &worktree2].into_iter().enumerate() {
        assert!(backend.discard_worktree(tree).is_err());
        assert!(tree.path.join("note.txt").exists());
        for args in [
            vec![
                "switch".to_owned(),
                "-c".to_owned(),
                format!("preserve-{index}"),
            ],
            vec!["add".to_owned(), "note.txt".to_owned()],
            vec![
                "commit".to_owned(),
                "-m".to_owned(),
                "preserve changes".to_owned(),
            ],
        ] {
            assert!(
                Command::new("git")
                    .arg("-C")
                    .arg(&tree.path)
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
    }
    assert_eq!(
        backend.discard_worktree(&worktree).unwrap().state,
        WorktreeState::Discarded
    );
    assert_eq!(
        backend.discard_worktree(&worktree2).unwrap().state,
        WorktreeState::Discarded
    );
    assert!(!worktree.path.exists());
    assert!(!worktree2.path.exists());
}

#[test]
fn git_status_keeps_rename_source_and_untracked_diff() {
    let directory = tempfile::tempdir().unwrap();
    let repository = directory.path().join("repo");
    fs::create_dir_all(&repository).unwrap();
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .arg("-C")
            .arg(&repository)
            .args(args)
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "snowfairy@example.invalid"]);
    git(&["config", "user.name", "Snowfairy Test"]);
    fs::write(repository.join("old.txt"), "base\n").unwrap();
    git(&["add", "old.txt"]);
    git(&["commit", "-q", "-m", "base"]);

    fs::rename(repository.join("old.txt"), repository.join("renamed.txt")).unwrap();
    git(&["add", "-A"]);
    let backend = LocalGitBackend::new(
        directory.path().join("state"),
        directory.path().join("worktrees"),
    );
    let status = backend.status(&repository).unwrap();
    assert_eq!(status.files.len(), 1);
    assert_eq!(status.files[0].kind, ChangeKind::Renamed);
    assert_eq!(status.files[0].path, Path::new("renamed.txt"));
    assert_eq!(
        status.files[0].old_path.as_deref(),
        Some(Path::new("old.txt"))
    );

    fs::write(repository.join("new.txt"), "new file\n").unwrap();
    let diff = backend.diff(&repository, Path::new("new.txt")).unwrap();
    assert_eq!(diff.additions, 1);
    assert!(diff.patch.contains("new file"));
}
