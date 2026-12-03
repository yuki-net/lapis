use ext_git_contract::{GitAction, GitActionRequest, GitBackend};
use std::path::Path;

use super::support::*;

#[test]
fn first_commit_unstage_and_stale_head_are_handled_without_losing_working_files() {
    let (directory, backend) = setup();
    let root = directory.path();
    assert!(backend.status(root).unwrap().head.is_empty());
    save(root, "first\n");
    assert!(
        act(
            &backend,
            root,
            GitAction::Diff {
                path: "note.txt".into(),
                staged: false
            }
        )
        .contains("+first")
    );
    act(
        &backend,
        root,
        GitAction::Stage {
            path: "note.txt".into(),
        },
    );
    act(
        &backend,
        root,
        GitAction::Unstage {
            path: "note.txt".into(),
        },
    );
    assert!(root.join("note.txt").exists());
    commit(&backend, root, "first commit");
    assert!(act(&backend, root, GitAction::History).contains("first commit"));
    assert!(
        backend
            .execute(
                root,
                GitActionRequest {
                    action: GitAction::Commit {
                        message: "stale".into()
                    },
                    expected_head: Some(String::new())
                }
            )
            .is_err()
    );
    assert!(
        backend
            .execute(
                root,
                GitActionRequest {
                    action: GitAction::Stage {
                        path: "../outside".into()
                    },
                    expected_head: Some(backend.status(root).unwrap().head)
                }
            )
            .is_err()
    );
}

#[test]
fn individual_hunks_stage_unstage_and_reject_changed_diffs() {
    let (directory, backend) = setup();
    let root = directory.path();
    let base = (0..30)
        .map(|index| format!("line {index}\n"))
        .collect::<String>();
    save(root, &base);
    commit(&backend, root, "base");
    let changed = base
        .replace("line 2\n", "first change\n")
        .replace("line 25\n", "second change\n");
    save(root, &changed);
    let patch = act(
        &backend,
        root,
        GitAction::Diff {
            path: "note.txt".into(),
            staged: false,
        },
    );
    assert_eq!(
        patch.lines().filter(|line| line.starts_with("@@ ")).count(),
        2
    );
    act(
        &backend,
        root,
        GitAction::StageHunk {
            path: "note.txt".into(),
            staged: false,
            hunk: 0,
            expected_patch: patch.clone(),
        },
    );
    let cached = act(
        &backend,
        root,
        GitAction::Diff {
            path: "note.txt".into(),
            staged: true,
        },
    );
    assert!(cached.contains("+first change"));
    assert!(!cached.contains("+second change"));
    let status = backend.status(root).unwrap();
    assert_eq!(
        status
            .files
            .iter()
            .filter(|file| file.path == Path::new("note.txt"))
            .count(),
        2
    );
    assert!(
        backend
            .execute(
                root,
                GitActionRequest {
                    action: GitAction::StageHunk {
                        path: "note.txt".into(),
                        staged: false,
                        hunk: 1,
                        expected_patch: patch
                    },
                    expected_head: Some(status.head)
                }
            )
            .is_err()
    );
    act(
        &backend,
        root,
        GitAction::Stage {
            path: "note.txt".into(),
        },
    );
    let cached = act(
        &backend,
        root,
        GitAction::Diff {
            path: "note.txt".into(),
            staged: true,
        },
    );
    act(
        &backend,
        root,
        GitAction::StageHunk {
            path: "note.txt".into(),
            staged: true,
            hunk: 1,
            expected_patch: cached,
        },
    );
    let cached = act(
        &backend,
        root,
        GitAction::Diff {
            path: "note.txt".into(),
            staged: true,
        },
    );
    assert!(cached.contains("+first change"));
    assert!(!cached.contains("+second change"));
    assert_eq!(
        std::fs::read_to_string(root.join("note.txt")).unwrap(),
        changed
    );
}

#[test]
fn text_diff_containing_binary_files_words_is_not_marked_binary() {
    let (directory, backend) = setup();
    let root = directory.path();
    save(root, "base\n");
    commit(&backend, root, "base");
    save(root, "Binary files are still text\n");
    let result = backend
        .execute(
            root,
            GitActionRequest {
                action: GitAction::Diff {
                    path: "note.txt".into(),
                    staged: false,
                },
                expected_head: None,
            },
        )
        .unwrap();
    let diff = result.diff.expect("structured diff");
    assert!(!diff.binary);
    assert!(diff.patch.contains("+Binary files are still text"));
}

#[test]
fn restore_rejects_stale_diff_and_amend_preserves_the_staged_content() {
    let (directory, backend) = setup();
    let root = directory.path();
    save(root, "base\n");
    commit(&backend, root, "initial");
    save(root, "first draft\n");
    let patch = act(
        &backend,
        root,
        GitAction::Diff {
            path: "note.txt".into(),
            staged: false,
        },
    );
    save(root, "newer draft\n");
    let request = GitActionRequest {
        action: GitAction::Restore {
            path: "note.txt".into(),
            expected_patch: patch,
        },
        expected_head: Some(backend.status(root).unwrap().head),
    };
    assert!(backend.execute(root, request).is_err());
    assert_eq!(
        std::fs::read_to_string(root.join("note.txt")).unwrap(),
        "newer draft\n"
    );
    let patch = act(
        &backend,
        root,
        GitAction::Diff {
            path: "note.txt".into(),
            staged: false,
        },
    );
    act(
        &backend,
        root,
        GitAction::Restore {
            path: "note.txt".into(),
            expected_patch: patch,
        },
    );
    assert_eq!(
        std::fs::read_to_string(root.join("note.txt")).unwrap(),
        "base\n"
    );
    save(root, "amended\n");
    act(
        &backend,
        root,
        GitAction::Stage {
            path: "note.txt".into(),
        },
    );
    act(
        &backend,
        root,
        GitAction::Amend {
            message: "amended message".into(),
        },
    );
    assert_eq!(
        git(root, &["log", "-1", "--format=%s"]).trim(),
        "amended message"
    );
    assert_eq!(git(root, &["show", "HEAD:note.txt"]), "amended\n");
    assert_eq!(git(root, &["rev-list", "--count", "HEAD"]).trim(), "1");
}
