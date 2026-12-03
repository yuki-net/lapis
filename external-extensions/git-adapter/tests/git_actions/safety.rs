use ext_git_contract::{GitAction, GitActionRequest, GitBackend};
use std::path::Path;

use super::support::*;

#[test]
fn literal_paths_do_not_stage_other_files_matching_git_pathspecs() {
    let (directory, backend) = setup();
    let root = directory.path();
    for name in ["[a].txt", "a.txt"] {
        std::fs::write(root.join(name), name).unwrap();
    }
    act(
        &backend,
        root,
        GitAction::Stage {
            path: "[a].txt".into(),
        },
    );
    let status = backend.status(root).unwrap();
    assert!(
        status
            .files
            .iter()
            .any(|file| file.path == Path::new("[a].txt") && file.staged)
    );
    assert!(
        status
            .files
            .iter()
            .any(|file| file.path == Path::new("a.txt") && !file.staged)
    );
    assert!(
        !status
            .files
            .iter()
            .any(|file| file.path == Path::new("a.txt") && file.staged)
    );
    act(
        &backend,
        root,
        GitAction::Unstage {
            path: "[a].txt".into(),
        },
    );
    assert!(
        backend
            .status(root)
            .unwrap()
            .files
            .iter()
            .all(|file| !file.staged)
    );
}

#[test]
fn stale_stash_selection_cannot_apply_pop_or_drop_a_different_stash() {
    let (directory, backend) = setup();
    let root = directory.path();
    save(root, "base\n");
    commit(&backend, root, "base");
    save(root, "first\n");
    act(
        &backend,
        root,
        GitAction::StashPush {
            message: "first".into(),
        },
    );
    let first = git(root, &["rev-parse", "stash@{0}"]).trim().to_owned();
    save(root, "second\n");
    act(
        &backend,
        root,
        GitAction::StashPush {
            message: "second".into(),
        },
    );
    let before = git(root, &["stash", "list", "--format=%H"]);
    for action in [
        GitAction::StashApply {
            index: 0,
            expected_oid: first.clone(),
        },
        GitAction::StashPop {
            index: 0,
            expected_oid: first.clone(),
        },
        GitAction::StashDrop {
            index: 0,
            expected_oid: first.clone(),
        },
    ] {
        assert!(
            backend
                .execute(
                    root,
                    GitActionRequest {
                        action,
                        expected_head: Some(backend.status(root).unwrap().head),
                    }
                )
                .is_err()
        );
        assert_eq!(git(root, &["stash", "list", "--format=%H"]), before);
        assert_eq!(
            std::fs::read_to_string(root.join("note.txt")).unwrap(),
            "base\n"
        );
    }
    act(
        &backend,
        root,
        GitAction::StashApply {
            index: 1,
            expected_oid: first,
        },
    );
    assert_eq!(
        std::fs::read_to_string(root.join("note.txt")).unwrap(),
        "first\n"
    );
    assert_eq!(git(root, &["stash", "list", "--format=%H"]), before);
}
