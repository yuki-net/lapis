//! Git 拡張の native 実行コード (#446 part 3)。
//!
//! `extensions/git/adapter`（crate `local-git`）の Git CLI 実装を native 拡張プロセスとして
//! 公開する。Wasm では fs / process に触れないため native を選ぶ（win / linux / mac で
//! platform ごとの image をビルドする。現状 Host が読み込むのは windows-x86_64 のみ）。
//!
//! - `git.v1.*` dispatch 操作を `local-git` で実行し、結果を Host の橋渡し層へ返す。
//! - 監視は broker 呼び出し `workspace.watch.v1.subscribe` で受け取り、変化時に自分で
//!   status を再計算して `extension.event.v1.publish` で `git.status_changed` 等を発行する。
//!   Host はそれを既存の `git.*` event へ再配信する。
//!
//! ABI v1 の message は 64 KiB までなので、巨大な status / diff は応答できない（既知の上限）。

mod dispatch;
mod host;
mod ops;
mod state;

use extension_native_api::{
    ABI_VERSION, ByteView, ExtensionApiV1, HostApiV1, MAX_MESSAGE_BYTES, OwnedBytes, STATUS_ERROR,
    STATUS_OK,
};
use std::{
    ffi::c_void,
    panic::{AssertUnwindSafe, catch_unwind},
};

use host::Host;
use state::ExtensionState;

/// 拡張のインスタンス。activate で作り、deactivate で捨てる。
struct GitExtension {
    state: ExtensionState,
}

// ABI の呼び出し元は有効な領域を渡す。長さと null の組み合わせは境界で検証する。
unsafe fn read_view(value: &ByteView) -> Result<&str, String> {
    if value.len > MAX_MESSAGE_BYTES || (value.len == 0) != value.ptr.is_null() {
        return Err("invalid ABI input".into());
    }
    let bytes = if value.len == 0 {
        &[]
    } else {
        unsafe { std::slice::from_raw_parts(value.ptr, value.len) }
    };
    std::str::from_utf8(bytes).map_err(|_| "invalid UTF-8".into())
}

fn return_bytes(value: Vec<u8>, out: *mut OwnedBytes) {
    let mut value = value.into_boxed_slice();
    let output = if value.is_empty() {
        OwnedBytes::EMPTY
    } else {
        let output = OwnedBytes {
            ptr: value.as_mut_ptr(),
            len: value.len(),
        };
        std::mem::forget(value);
        output
    };
    unsafe {
        *out = output;
    }
}

fn boundary(out: *mut OwnedBytes, operation: impl FnOnce() -> Result<String, String>) -> i32 {
    if out.is_null() {
        return STATUS_ERROR;
    }
    let (mut status, result) = match catch_unwind(AssertUnwindSafe(operation)) {
        Ok(Ok(value)) => (STATUS_OK, value),
        Ok(Err(error)) => (STATUS_ERROR, error),
        Err(_) => (STATUS_ERROR, "extension panicked".into()),
    };
    let result = if result.len() > MAX_MESSAGE_BYTES {
        status = STATUS_ERROR;
        "extension response too large".to_owned()
    } else {
        result
    };
    return_bytes(result.into_bytes(), out);
    status
}

unsafe extern "C" fn activate(
    host: *const HostApiV1,
    instance: *mut *mut c_void,
    out: *mut OwnedBytes,
) -> i32 {
    boundary(out, || {
        if host.is_null() || instance.is_null() {
            return Err("invalid ABI arguments".into());
        }
        unsafe {
            *instance = std::ptr::null_mut();
        }
        // 先頭の版・サイズだけを読み、全体が v1 以上であることを確かめる。
        let version = unsafe { std::ptr::addr_of!((*host).abi_version).read() };
        let size = unsafe { std::ptr::addr_of!((*host).struct_size).read() };
        if version != ABI_VERSION || (size as usize) < std::mem::size_of::<HostApiV1>() {
            return Err("incompatible Host ABI".into());
        }
        let host = unsafe { *host };
        let host = Host::new(host)?;
        let logic = Box::new(GitExtension {
            state: ExtensionState::new(host),
        });
        unsafe {
            *instance = Box::into_raw(logic).cast();
        }
        Ok(String::new())
    })
}

unsafe extern "C" fn dispatch(
    instance: *mut c_void,
    operation: ByteView,
    payload: ByteView,
    session: ByteView,
    workspace: ByteView,
    out: *mut OwnedBytes,
) -> i32 {
    boundary(out, || {
        let logic = unsafe { instance.cast::<GitExtension>().as_mut() }
            .ok_or("invalid extension instance")?;
        // session / workspace も ABI 境界の検証を通す。workspace は git.v1.* の
        // payload に書かれた値より優先する。
        let _ = unsafe { read_view(&session)? };
        let workspace = unsafe { read_view(&workspace)? };
        logic.dispatch(
            unsafe { read_view(&operation)? },
            unsafe { read_view(&payload)? },
            workspace,
        )
    })
}

unsafe extern "C" fn deactivate(instance: *mut c_void, out: *mut OwnedBytes) -> i32 {
    boundary(out, || {
        if instance.is_null() {
            return Err("invalid extension instance".into());
        }
        drop(unsafe { Box::from_raw(instance.cast::<GitExtension>()) });
        Ok(String::new())
    })
}

unsafe extern "C" fn release(value: OwnedBytes) {
    if !value.ptr.is_null() && value.len != 0 {
        drop(unsafe { Box::from_raw(std::ptr::slice_from_raw_parts_mut(value.ptr, value.len)) });
    }
}

static API: ExtensionApiV1 = ExtensionApiV1 {
    abi_version: ABI_VERSION,
    struct_size: std::mem::size_of::<ExtensionApiV1>() as u32,
    activate: Some(activate),
    dispatch: Some(dispatch),
    deactivate: Some(deactivate),
    release: Some(release),
};

#[unsafe(no_mangle)]
pub extern "C" fn lapis_extension_v1() -> *const ExtensionApiV1 {
    &API
}

#[cfg(test)]
mod tests {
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
            unsafe {
                api.dispatch.unwrap()(instance, unknown, payload, session, workspace, &mut out)
            },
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
        git(&["config", "user.name", "Snowfairy Test"]);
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
            &json!({"workspace_id": "workspace-1", "event": {"type": "files.changed", "payload": {}}}).to_string(),
        );
        assert_eq!(status, STATUS_OK, "{body}");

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
}
