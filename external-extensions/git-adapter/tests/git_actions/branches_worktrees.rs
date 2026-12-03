use ext_git_adapter::LocalGitBackend;
use ext_git_contract::{ConflictSide, GitAction, GitActionRequest, GitBackend};

use super::support::*;

#[test]
fn branch_stash_and_merge_conflicts_can_be_resolved_explicitly() {
    let (directory, backend) = setup();
    let root = directory.path();
    save(root, "base\n");
    commit(&backend, root, "base");
    act(
        &backend,
        root,
        GitAction::CreateBranch {
            name: "topic".into(),
        },
    );
    act(
        &backend,
        root,
        GitAction::SwitchBranch {
            name: "topic".into(),
        },
    );
    save(root, "topic\n");
    commit(&backend, root, "topic");
    act(
        &backend,
        root,
        GitAction::SwitchBranch {
            name: "main".into(),
        },
    );
    save(root, "stashed\n");
    act(
        &backend,
        root,
        GitAction::StashPush {
            message: "draft".into(),
        },
    );
    assert!(act(&backend, root, GitAction::Stashes).contains("draft"));
    act(
        &backend,
        root,
        GitAction::StashPop {
            index: 0,
            expected_oid: git(root, &["rev-parse", "stash@{0}"]).trim().to_owned(),
        },
    );
    assert_eq!(
        std::fs::read_to_string(root.join("note.txt")).unwrap(),
        "stashed\n"
    );
    commit(&backend, root, "main change");
    let request = GitActionRequest {
        action: GitAction::Merge {
            branch: "topic".into(),
        },
        expected_head: Some(backend.status(root).unwrap().head),
    };
    assert!(backend.execute(root, request).is_err());
    assert!(
        std::fs::read_to_string(root.join("note.txt"))
            .unwrap()
            .contains("<<<<<<<")
    );
    act(
        &backend,
        root,
        GitAction::Resolve {
            path: "note.txt".into(),
            side: ConflictSide::Theirs,
        },
    );
    assert_eq!(
        std::fs::read_to_string(root.join("note.txt")).unwrap(),
        "topic\n"
    );
    commit(&backend, root, "resolve merge");
    act(
        &backend,
        root,
        GitAction::DeleteBranch {
            name: "topic".into(),
        },
    );
    assert!(!act(&backend, root, GitAction::Branches).contains("topic"));
}

#[test]
fn concurrent_clients_in_different_worktrees_cannot_drop_the_next_stash() {
    let (directory, backend) = setup();
    let root = directory.path();
    save(root, "base\n");
    commit(&backend, root, "base");
    let sibling = tempfile::tempdir().unwrap();
    let tree = sibling.path().join("topic");
    git(
        root,
        &["worktree", "add", "--detach", tree.to_str().unwrap()],
    );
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
    let selected = git(root, &["rev-parse", "stash@{0}"]).trim().to_owned();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let handles = [root.to_owned(), tree]
        .into_iter()
        .map(|path| {
            let backend =
                LocalGitBackend::new(sibling.path().join("state"), sibling.path().join("trees"));
            let request = GitActionRequest {
                expected_head: Some(backend.status(&path).unwrap().head),
                action: GitAction::StashDrop {
                    index: 0,
                    expected_oid: selected.clone(),
                },
            };
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                backend.execute(&path, request)
            })
        })
        .collect::<Vec<_>>();
    let succeeded = handles
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .filter(Result::is_ok)
        .count();
    assert_eq!(succeeded, 1);
    assert_eq!(git(root, &["stash", "list", "--format=%H"]).trim(), first);
}

#[test]
fn worktree_discovery_rejects_a_directory_rebound_to_an_unrelated_repository() {
    let (directory, backend) = setup();
    let root = directory.path();
    save(root, "base\n");
    commit(&backend, root, "base");
    let sibling = tempfile::tempdir().unwrap();
    let tree = sibling.path().join("topic");
    git(
        root,
        &["worktree", "add", "--detach", tree.to_str().unwrap()],
    );
    assert_eq!(backend.worktrees(root).unwrap().len(), 1);
    let unrelated = tempfile::tempdir().unwrap();
    git(unrelated.path(), &["init", "-b", "main"]);
    std::fs::write(
        tree.join(".git"),
        format!("gitdir: {}\n", unrelated.path().join(".git").display()),
    )
    .unwrap();
    assert!(backend.worktrees(root).unwrap().is_empty());
}

#[test]
fn discovery_is_shallow_and_finds_worktree_git_files() {
    let (directory, backend) = setup();
    let root = directory.path();
    save(root, "initial\n");
    commit(&backend, root, "initial");
    let nested = root.join("nested");
    std::fs::create_dir(&nested).unwrap();
    git(&nested, &["init", "-b", "main"]);
    let ignored = root.join("container");
    std::fs::create_dir(&ignored).unwrap();
    let deep = ignored.join("deep");
    std::fs::create_dir(&deep).unwrap();
    git(&deep, &["init", "-b", "main"]);
    let tree = root.join("linked");
    git(
        root,
        &["worktree", "add", "--detach", tree.to_str().unwrap()],
    );
    assert!(tree.join(".git").is_file());
    let found = backend.discover_repositories(root).unwrap();
    assert_eq!(found.len(), 3);
    for expected in [root.to_path_buf(), nested, tree] {
        assert!(found.contains(&expected.canonicalize().unwrap()));
    }
    assert!(!found.contains(&deep.canonicalize().unwrap()));
}
