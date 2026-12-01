//! Host の Terminal は worktree の削除予約を止める（Desktop の in-process 接続も同じ service）。

#[test]
fn active_host_terminal_blocks_worktree_removal() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().canonicalize().unwrap();
    let host = host::BackendHost::start().unwrap();
    host.register_workspace(&root).unwrap();
    let terminals = host.terminals();

    let profiles = terminals.profiles(&root).unwrap();
    let profile = profiles.default.clone().expect("default profile is set");
    let id = terminals
        .start_profile(&root, 160, 40, Some(&profile))
        .unwrap();
    assert!(
        host.service()
            .reserve_worktree_removal(root.clone())
            .is_err(),
        "Terminal が動いている worktree は削除できない"
    );

    terminals.terminate(&id).unwrap();
    host.service()
        .reserve_worktree_removal(root.clone())
        .expect("Terminal を終了した後は予約できる");
    host.service().release_worktree_removal(&root);
}
