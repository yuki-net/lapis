use ext_git_contract::{GitAction, GitActionRequest, GitBackend};

use super::support::*;

#[test]
fn fetch_pull_and_push_use_the_selected_repository_and_configured_remote() {
    let (directory, backend) = setup();
    let root = directory.path();
    save(root, "base\n");
    commit(&backend, root, "base");
    let remote = tempfile::tempdir().unwrap();
    git(remote.path(), &["init", "--bare"]);
    git(
        root,
        &["remote", "add", "origin", remote.path().to_str().unwrap()],
    );
    act(&backend, root, GitAction::Push);
    git(remote.path(), &["symbolic-ref", "HEAD", "refs/heads/main"]);
    let peer_parent = tempfile::tempdir().unwrap();
    let peer = peer_parent.path().join("peer");
    git(
        peer_parent.path(),
        &[
            "clone",
            remote.path().to_str().unwrap(),
            peer.to_str().unwrap(),
        ],
    );
    git(&peer, &["config", "user.name", "Snowfairy Test"]);
    git(
        &peer,
        &["config", "user.email", "snowfairy@example.invalid"],
    );
    git(&peer, &["config", "core.autocrlf", "false"]);
    git(
        &peer,
        &[
            "config",
            "core.hooksPath",
            peer_parent.path().join("no-hooks").to_str().unwrap(),
        ],
    );
    save(&peer, "peer update\n");
    commit(&backend, &peer, "peer update");
    act(&backend, &peer, GitAction::Push);
    act(&backend, root, GitAction::Fetch);
    act(&backend, root, GitAction::Pull);
    assert_eq!(
        std::fs::read_to_string(root.join("note.txt")).unwrap(),
        "peer update\n"
    );
    save(root, "local change\n");
    commit(&backend, root, "local change");
    save(&peer, "diverged change\n");
    commit(&backend, &peer, "diverged change");
    act(&backend, &peer, GitAction::Push);
    let head = backend.status(root).unwrap().head;
    assert!(
        backend
            .execute(
                root,
                GitActionRequest {
                    action: GitAction::Pull,
                    expected_head: Some(head.clone())
                }
            )
            .is_err()
    );
    assert_eq!(backend.status(root).unwrap().head, head);
    assert_eq!(
        std::fs::read_to_string(root.join("note.txt")).unwrap(),
        "local change\n"
    );
}

#[test]
fn action_results_include_structured_diff_and_stash() {
    let (directory, backend) = setup();
    let root = directory.path();
    save(root, "before\n");
    commit(&backend, root, "initial");
    save(root, "after\n");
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
    let diff = result.diff.unwrap();
    assert_eq!((diff.additions, diff.deletions, diff.binary), (1, 1, false));
    act(
        &backend,
        root,
        GitAction::StashPush {
            message: "draft with spaces".into(),
        },
    );
    let result = backend
        .execute(
            root,
            GitActionRequest {
                action: GitAction::Stashes,
                expected_head: None,
            },
        )
        .unwrap();
    assert_eq!(result.stashes.len(), 1);
    assert_eq!(result.stashes[0].index, 0);
    assert_eq!(
        result.stashes[0].oid,
        git(root, &["rev-parse", "stash@{0}"]).trim()
    );
    assert!(result.stashes[0].subject.contains("draft with spaces"));
}
