use super::*;
use serde_json::{Value, json};

unsafe extern "C" fn host_call(
    context: *mut c_void,
    method: ByteView,
    payload: ByteView,
    out: *mut OwnedBytes,
) -> i32 {
    let calls = unsafe { &mut *context.cast::<Vec<String>>() };
    let method = unsafe { read_view(&method) }.unwrap().to_owned();
    let payload = unsafe { read_view(&payload) }.unwrap().to_owned();
    calls.push(format!("{method} {payload}"));
    return_bytes(b"{}".to_vec(), out);
    STATUS_OK
}

unsafe extern "C" fn host_release(_: *mut c_void, value: OwnedBytes) {
    unsafe { release(value) };
}

unsafe fn take(value: OwnedBytes) -> String {
    let bytes = unsafe { copy_output_for_test(value) }.unwrap();
    unsafe { release(value) };
    String::from_utf8(bytes).unwrap()
}

unsafe fn copy_output_for_test(value: OwnedBytes) -> Result<Vec<u8>, String> {
    if value.len > MAX_MESSAGE_BYTES || (value.len == 0) != value.ptr.is_null() {
        return Err("invalid ABI output".into());
    }
    if value.len == 0 {
        return Ok(Vec::new());
    }
    Ok(unsafe { std::slice::from_raw_parts(value.ptr, value.len) }.to_vec())
}

fn host_api(calls: &mut Vec<String>) -> HostApiV1 {
    HostApiV1 {
        abi_version: ABI_VERSION,
        struct_size: std::mem::size_of::<HostApiV1>() as u32,
        context: (calls as *mut Vec<String>).cast(),
        call: Some(host_call),
        release: Some(host_release),
    }
}

#[test]
fn abi_rejects_incompatible_host_and_unknown_operations() {
    let mut calls = Vec::new();
    let api = unsafe { &*lapis_extension_v1() };
    let mut instance = std::ptr::null_mut();
    let mut out = OwnedBytes::EMPTY;

    let mut host = host_api(&mut calls);
    host.abi_version = 2;
    assert_eq!(
        unsafe { api.activate.unwrap()(&host, &mut instance, &mut out) },
        STATUS_ERROR
    );
    assert!(instance.is_null());
    assert!(unsafe { take(out) }.contains("incompatible"));

    host.abi_version = ABI_VERSION;
    assert_eq!(
        unsafe { api.activate.unwrap()(&host, &mut instance, &mut out) },
        STATUS_OK
    );
    assert!(!instance.is_null());

    let unknown = ByteView::from_bytes(b"git.v1.nope");
    let payload = ByteView::from_bytes(br#"{"workspace_id":"w","root":"/tmp/x"}"#);
    let session = ByteView::from_bytes(b"s");
    let workspace = ByteView::from_bytes(b"w");
    assert_eq!(
        unsafe { api.dispatch.unwrap()(instance, unknown, payload, session, workspace, &mut out) },
        STATUS_ERROR
    );
    assert!(unsafe { take(out) }.contains("unknown operation"));

    assert_eq!(
        unsafe { api.deactivate.unwrap()(instance, &mut out) },
        STATUS_OK
    );
}

#[test]
fn status_operation_reports_invalid_payload_and_absolute_root_requirement() {
    // 実 git repo を作って status 経由の往復と event 発行を確認する。
    let directory = tempfile::tempdir().unwrap();
    let repo = directory.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.email", "lapis@example.invalid"]);
    git(&["config", "user.name", "Lapis Test"]);
    std::fs::write(repo.join("note.txt"), "base\n").unwrap();
    git(&["add", "note.txt"]);
    git(&["commit", "-q", "-m", "initial"]);

    let mut calls = Vec::new();
    let host = host_api(&mut calls);
    let api = unsafe { &*lapis_extension_v1() };
    let mut instance = std::ptr::null_mut();
    let mut out = OwnedBytes::EMPTY;
    assert_eq!(
        unsafe { api.activate.unwrap()(&host, &mut instance, &mut out) },
        STATUS_OK
    );
    let mut dispatch = |operation: &str, payload: &str| {
        let result = unsafe {
            api.dispatch.unwrap()(
                instance,
                ByteView::from_bytes(operation.as_bytes()),
                ByteView::from_bytes(payload.as_bytes()),
                ByteView::from_bytes(b"session"),
                ByteView::from_bytes(b"workspace-1"),
                &mut out,
            )
        };
        let text = unsafe { take(out) };
        (result, text)
    };

    let root = repo.canonicalize().unwrap();
    let root_text = root.to_string_lossy().replace('\\', "/");
    let payload = json!({
        "workspace_id": "workspace-1",
        "root": root_text,
        "directory": root_text,
    })
    .to_string();
    let (status, body) = dispatch("git.v1.status", &payload);
    assert_eq!(status, STATUS_OK, "{body}");
    let result: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(result["snapshot"]["branch"], "main");
    assert_eq!(result["snapshot"]["files"].as_array().unwrap().len(), 0);
    assert_eq!(result["repository_root"], root.to_string_lossy().as_ref());
    // 監視購読と status 発行の 2 回の broker 呼び出し。
    assert!(
        calls
            .iter()
            .any(|call| call.starts_with("workspace.watch.v1.subscribe"))
    );
    assert!(
        calls
            .iter()
            .any(|call| call.starts_with("extension.event.v1.publish")
                && call.contains("git.status_changed"))
    );

    // 変更を加えると次の status で発行される event の revision が進み、files が載る。
    std::fs::write(repo.join("new.txt"), "new\n").unwrap();
    let (status, body) = dispatch("git.v1.status", &payload);
    assert_eq!(status, STATUS_OK, "{body}");
    let result: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(result["snapshot"]["revision"], 2);
    assert_eq!(result["snapshot"]["files"][0]["path"], "new.txt");

    // repositories は root 1 件を返す。
    let (status, body) = dispatch(
        "git.v1.repositories",
        &json!({"workspace_id": "workspace-1", "root": root_text}).to_string(),
    );
    assert_eq!(status, STATUS_OK, "{body}");
    let result: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(
        result["repositories"],
        json!([{"id": "root", "path": null}])
    );

    // payload の workspace_id を偽装しても、ABI context の workspace が使われる。
    let (status, body) = dispatch(
        "git.v1.status",
        &json!({
            "workspace_id": "forged",
            "root": root_text,
            "repository_id": "root",
        })
        .to_string(),
    );
    assert_eq!(status, STATUS_OK, "{body}");
    let result: Value = serde_json::from_str(&body).unwrap();
    assert_eq!(result["snapshot"]["workspace_id"], "workspace-1");

    // workspace_event 通知で再計算される。
    let (status, body) = dispatch(
        "lapis.system.workspace_event",
        &json!({"workspace_id": "workspace-1", "event": {"type": "files.changed", "payload": {}}})
            .to_string(),
    );
    assert_eq!(status, STATUS_OK, "{body}");

    assert_eq!(
        unsafe { api.deactivate.unwrap()(instance, &mut out) },
        STATUS_OK
    );
}

/// `git.v1.read` として承認された要求では、変更 action を実行しない。
#[test]
fn read_operation_rejects_mutating_actions() {
    let mut calls = Vec::new();
    let host = host_api(&mut calls);
    let api = unsafe { &*lapis_extension_v1() };
    let mut instance = std::ptr::null_mut();
    let mut out = OwnedBytes::EMPTY;
    assert_eq!(
        unsafe { api.activate.unwrap()(&host, &mut instance, &mut out) },
        STATUS_OK
    );

    let payload = json!({
        "workspace_id": "workspace-1",
        "root": "/does-not-exist",
        "request": {
            "action": { "action": "stage", "path": "note.txt" },
            "expected_head": null,
        },
    })
    .to_string();
    let status = unsafe {
        api.dispatch.unwrap()(
            instance,
            ByteView::from_bytes(b"git.v1.read"),
            ByteView::from_bytes(payload.as_bytes()),
            ByteView::from_bytes(b"session"),
            ByteView::from_bytes(b"workspace-1"),
            &mut out,
        )
    };
    let body = unsafe { take(out) };
    assert_eq!(status, STATUS_ERROR);
    assert!(body.contains("read operation cannot mutate"), "{body}");

    assert_eq!(
        unsafe { api.deactivate.unwrap()(instance, &mut out) },
        STATUS_OK
    );
}

#[test]
fn relative_paths_are_confined_to_the_workspace_root() {
    let directory = tempfile::tempdir().unwrap();
    let repo = directory.path().join("repo");
    let outside = directory.path().join("outside");
    std::fs::create_dir_all(repo.join("sub")).unwrap();
    std::fs::create_dir_all(&outside).unwrap();
    let git = |args: &[&str]| {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.email", "lapis@example.invalid"]);
    git(&["config", "user.name", "Lapis Test"]);
    std::fs::write(repo.join("note.txt"), "base\n").unwrap();
    git(&["add", "note.txt"]);
    git(&["commit", "-q", "-m", "initial"]);

    let mut calls = Vec::new();
    let host = host_api(&mut calls);
    let api = unsafe { &*lapis_extension_v1() };
    let mut instance = std::ptr::null_mut();
    let mut out = OwnedBytes::EMPTY;
    assert_eq!(
        unsafe { api.activate.unwrap()(&host, &mut instance, &mut out) },
        STATUS_OK
    );
    let root = repo.canonicalize().unwrap();
    let root_text = root.to_string_lossy().replace('\\', "/");
    let mut dispatch = |operation: &str, payload: Value| {
        let result = unsafe {
            api.dispatch.unwrap()(
                instance,
                ByteView::from_bytes(operation.as_bytes()),
                ByteView::from_bytes(payload.to_string().as_bytes()),
                ByteView::from_bytes(b"session"),
                ByteView::from_bytes(b"workspace-1"),
                &mut out,
            )
        };
        (result, unsafe { take(out) })
    };

    // Workspace 内の相対 directory は解決できる。
    let (status, body) = dispatch(
        "git.v1.status",
        json!({"workspace_id": "workspace-1", "root": root_text, "repository_id": "path:sub"}),
    );
    assert_eq!(status, STATUS_OK, "{body}");

    // `..`・絶対 path・backslash 区切りは Workspace 外として拒否する。
    for repository_id in [
        "path:../outside",
        "path:/absolute",
        "path:C:/outside",
        "path:sub\\child",
    ] {
        let (status, body) = dispatch(
            "git.v1.status",
            json!({"workspace_id": "workspace-1", "root": root_text, "repository_id": repository_id}),
        );
        assert_eq!(status, STATUS_ERROR, "{repository_id}: {body}");
    }
    for path in ["../outside/note.txt", "/absolute/note.txt", "sub\\child"] {
        let (status, body) = dispatch(
            "git.v1.diff",
            json!({"workspace_id": "workspace-1", "root": root_text, "path": path}),
        );
        assert_eq!(status, STATUS_ERROR, "{path}: {body}");
    }
    // root が相対なら拒否する。
    let (status, body) = dispatch(
        "git.v1.status",
        json!({"workspace_id": "workspace-1", "root": "repo"}),
    );
    assert_eq!(status, STATUS_ERROR, "{body}");

    assert_eq!(
        unsafe { api.deactivate.unwrap()(instance, &mut out) },
        STATUS_OK
    );
}

#[test]
fn worktree_operations_return_client_snapshots() {
    // Client は WorktreeSnapshot（workspace_id + worktree_id）として読む。TaskWorktree の
    // まま返すと全 worktree 操作が「応答が不正」になるため、ABI 越しの形を固定する。
    let directory = tempfile::tempdir().unwrap();
    let repo = directory.path().join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let status = std::process::Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.email", "lapis@example.invalid"]);
    git(&["config", "user.name", "Lapis Test"]);
    std::fs::write(repo.join("note.txt"), "base\n").unwrap();
    git(&["add", "note.txt"]);
    git(&["commit", "-q", "-m", "initial"]);

    let mut calls = Vec::new();
    let host = host_api(&mut calls);
    let api = unsafe { &*lapis_extension_v1() };
    let mut instance = std::ptr::null_mut();
    let mut out = OwnedBytes::EMPTY;
    assert_eq!(
        unsafe { api.activate.unwrap()(&host, &mut instance, &mut out) },
        STATUS_OK
    );
    let mut dispatch = |operation: &str, payload: Value| {
        let result = unsafe {
            api.dispatch.unwrap()(
                instance,
                ByteView::from_bytes(operation.as_bytes()),
                ByteView::from_bytes(payload.to_string().as_bytes()),
                ByteView::from_bytes(b"session"),
                ByteView::from_bytes(b"workspace-1"),
                &mut out,
            )
        };
        (result, unsafe { take(out) })
    };

    let root = repo.canonicalize().unwrap();
    let root_text = root.to_string_lossy().replace('\\', "/");
    let base = json!({ "workspace_id": "workspace-1", "root": root_text });

    let (status, body) = dispatch("git.v1.create_worktree", base.clone());
    assert_eq!(status, STATUS_OK, "{body}");
    let result: Value = serde_json::from_str(&body).unwrap();
    let created: git::WorktreeSnapshot = serde_json::from_value(result["worktree"].clone())
        .expect("create_worktree は WorktreeSnapshot を返す");
    assert_eq!(created.workspace_id.as_str(), "workspace-1");

    let (status, body) = dispatch("git.v1.worktrees", base.clone());
    assert_eq!(status, STATUS_OK, "{body}");
    let result: Value = serde_json::from_str(&body).unwrap();
    let listed: Vec<git::WorktreeSnapshot> = serde_json::from_value(result["worktrees"].clone())
        .expect("worktrees は WorktreeSnapshot の配列を返す");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].worktree_id, created.worktree_id);

    let (status, body) = dispatch(
        "git.v1.import_file",
        json!({
            "workspace_id": "workspace-1",
            "root": root_text,
            "worktree_id": created.worktree_id.as_str(),
            "path": "note.txt",
        }),
    );
    assert_eq!(status, STATUS_OK, "{body}");
    let result: Value = serde_json::from_str(&body).unwrap();
    let imported: git::WorktreeSnapshot = serde_json::from_value(result["worktree"].clone())
        .expect("import_file は WorktreeSnapshot を返す");
    assert_eq!(imported.state, git::WorktreeState::Integrated);

    let (status, body) = dispatch(
        "git.v1.discard_worktree",
        json!({
            "workspace_id": "workspace-1",
            "root": root_text,
            "worktree_id": created.worktree_id.as_str(),
        }),
    );
    assert_eq!(status, STATUS_OK, "{body}");
    let result: Value = serde_json::from_str(&body).unwrap();
    let discarded: git::WorktreeSnapshot = serde_json::from_value(result["worktree"].clone())
        .expect("discard_worktree は WorktreeSnapshot を返す");
    assert_eq!(discarded.state, git::WorktreeState::Discarded);

    assert_eq!(
        unsafe { api.deactivate.unwrap()(instance, &mut out) },
        STATUS_OK
    );
}

#[test]
fn absolute_file_paths_in_status_are_rejected() {
    let status = git::RepositoryStatus {
        root: std::path::PathBuf::from("/repo"),
        branch: "main".into(),
        head: "abc".into(),
        files: vec![git::ChangedFile {
            path: std::path::PathBuf::from("/outside/secret.txt"),
            old_path: None,
            kind: git::ChangeKind::Modified,
            staged: false,
        }],
    };
    assert!(
        crate::state::project_status(&status, "workspace-1", None).is_err(),
        "absolute file path must not reach the wire"
    );
}
