use host_app::BackendHost;

/// Host が所有する Terminal が作業ディレクトリで動いている間は、worktree を破棄できない。
#[test]
fn active_terminal_blocks_worktree_removal() {
    let root = tempfile::tempdir().unwrap();
    let host = BackendHost::start().unwrap();
    let _workspace = host.register_workspace(root.path()).unwrap();
    let terminals = host.terminals();
    let id = terminals.start(root.path(), 80, 24).unwrap();

    assert!(
        host.service()
            .reserve_worktree_removal(root.path().to_owned())
            .is_err(),
        "Terminal が動いている間は予約できない"
    );

    terminals.terminate(&id).unwrap();
    host.service()
        .reserve_worktree_removal(root.path().to_owned())
        .unwrap();
    host.service().release_worktree_removal(root.path());
}
