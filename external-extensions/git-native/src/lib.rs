//! Git 拡張の native 実行コード (#446 part 3)。
//!
//! `external-extensions/git-adapter`（crate `ext-git-adapter`）の Git CLI 実装を native 拡張プロセスとして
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
mod paths;
mod state;

use protocol_extension_api::{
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
pub extern "C" fn snowfairy_extension_v1() -> *const ExtensionApiV1 {
    &API
}

#[cfg(test)]
mod tests;
