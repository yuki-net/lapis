//! 独立した拡張ホストプロセス内で component を実行する。
//! component の信頼と導入状態は呼び出し元が検証する。

#[cfg(feature = "worker")]
use std::{collections::BTreeMap, sync::Arc};

#[cfg(feature = "worker")]
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Serialize};
#[cfg(feature = "worker")]
use wasmtime::{
    Config, Engine, Store, StoreLimits, StoreLimitsBuilder,
    component::{Component, Instance, Linker, ResourceTable},
};
#[cfg(feature = "worker")]
use wasmtime_wasi::{WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};

#[cfg(feature = "worker")]
pub mod native;
pub mod supervisor;

#[cfg(feature = "worker")]
#[allow(dead_code)]
mod pty_bindings {
    wasmtime::component::bindgen!({
        path: "../../protocol/extension-api/wit/pty-v1",
        world: "pty-host",
    });
}
#[cfg(feature = "worker")]
#[allow(dead_code)]
mod process_info_bindings {
    wasmtime::component::bindgen!({
        path: "../../protocol/extension-api/wit/process-info-v1",
        world: "process-info-host",
    });
}
#[cfg(feature = "worker")]
mod pty_worker;

/// 双方向の能力呼び出し。操作名と payload は能力契約側が定める。
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HostCall {
    pub kind: String,
    pub id: u64,
    pub extension: String,
    pub method: String,
    pub payload: serde_json::Value,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct HostReply {
    pub kind: String,
    pub id: u64,
    pub result: Result<serde_json::Value, String>,
}

/// manifest の package 契約とは別の component ライフサイクル契約。
pub const LIFECYCLE_CONTRACT: &str = "snowfairy.extension.lifecycle";
pub const LIFECYCLE_VERSION: &str = "1.0.0";
pub const PTY_VERSION: &str = "1.0.0";
pub const PROCESS_INFO_CONTRACT: &str = "snowfairy.process.info";
pub const PROCESS_INFO_VERSION: &str = "1.0.0";
pub const DISPATCH_CONTRACT: &str = "snowfairy.extension.dispatch";
pub const DISPATCH_VERSION: &str = "1.0.0";
pub const NATIVE_ABI_CONTRACT: &str = "snowfairy.extension.native-abi";
pub const NATIVE_ABI_VERSION: &str = "1.0.0";
pub const MAX_DISPATCH_BYTES: usize = 64 * 1024;
/// Host のみが送信するライフサイクル通知の名前空間。
pub const SYSTEM_OPERATION_PREFIX: &str = "snowfairy.system.";
pub const SESSION_DETACHED_OPERATION: &str = "snowfairy.system.session-detached";
pub const RELEASE_CLAIMS_OPERATION: &str = "snowfairy.system.release-claims";
/// Host が購読中の拡張へ送る Workspace 監視通知。payload は
/// `{"workspace_id": ..., "event": {"type": ..., "payload": ...}}`。
pub const WORKSPACE_EVENT_OPERATION: &str = "snowfairy.system.workspace_event";

/// Host が認証済み接続から生成する。Client の payload からは受け取らない。
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct InvocationContext {
    pub session: String,
    pub workspace: String,
}

impl InvocationContext {
    pub fn valid(&self) -> bool {
        !self.session.is_empty()
            && self.session.len() <= 256
            && !self.workspace.is_empty()
            && self.workspace.len() <= 256
    }
}

#[cfg(feature = "worker")]
const MAX_COMPONENT_BYTES: usize = 8 * 1024 * 1024;
#[cfg(feature = "worker")]
const MAX_LINE_BYTES: u64 = 12 * 1024 * 1024;
#[cfg(feature = "worker")]
const MAX_EXTENSIONS: usize = 64;
#[cfg(feature = "worker")]
const MEMORY_LIMIT: usize = 64 * 1024 * 1024;
#[cfg(feature = "worker")]
const CALL_FUEL: u64 = 10_000_000;

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "command", rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    Handshake,
    Activate {
        id: String,
        component: String,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        require_dispatch: bool,
    },
    /// 呼び出し元が署名・互換性を確認した native image。
    ActivateNative {
        id: String,
        image: String,
    },
    Deactivate {
        id: String,
    },
    Dispatch {
        id: String,
        operation: String,
        payload: String,
        context: InvocationContext,
    },
    Shutdown,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Response {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lifecycle_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pty_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub process_info_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dispatch_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub native_version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<String>,
}

#[cfg(feature = "worker")]
mod runtime;
#[cfg(feature = "worker")]
mod serve;
#[cfg(feature = "worker")]
pub use runtime::ExtensionRuntime;
#[cfg(feature = "worker")]
pub use serve::serve;
