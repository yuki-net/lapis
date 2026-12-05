//! 切り離し可能な拡張を呼ぶ Client 側の port。
//!
//! 本体は拡張の操作名・DTO・package id を知らない。操作名と payload を決めるのは
//! 拡張の Client 実装で、この port は認証済みの接続で Host へ dispatch し、
//! 拡張の event を購読する経路だけを提供する。

use std::time::Duration;

use protocol_types::editor_core::WorkspaceId;
use protocol_wire::EventEnvelope;

/// dispatch の失敗。同期 port に結果を載せられない接続方式を `Unavailable` で表し、
/// 汎用の「未接続」文字列へ潰さない。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExtensionDispatchError {
    Failed(String),
    Unavailable(String),
}

impl ExtensionDispatchError {
    pub fn failed(message: impl Into<String>) -> Self {
        Self::Failed(message.into())
    }

    pub fn unavailable(message: impl Into<String>) -> Self {
        Self::Unavailable(message.into())
    }

    pub fn message(&self) -> &str {
        match self {
            Self::Failed(message) | Self::Unavailable(message) => message,
        }
    }
}

/// 拡張の event 購読。
pub trait ExtensionEventStream: Send {
    fn recv_timeout(&mut self, timeout: Duration) -> Result<Option<EventEnvelope>, String>;

    /// Host の連番とは独立した再取得要求。購読を引き直した接続が初期化を伝える。
    fn take_resync(&mut self) -> bool {
        false
    }
}

/// 拡張 dispatch と event 購読の接続。実装は platform ごとの接続が持つ。
pub trait ExtensionDispatch: Send + Sync {
    fn dispatch(
        &self,
        workspace: &WorkspaceId,
        extension: &str,
        operation: &str,
        payload: String,
    ) -> Result<String, ExtensionDispatchError>;

    fn subscribe(
        &self,
        workspace: &WorkspaceId,
        extension: &str,
    ) -> Result<Box<dyn ExtensionEventStream>, String>;

    /// Host の絶対 path を Client に返してよいか。Remote は許可しない。
    fn allows_host_paths(&self) -> bool {
        true
    }
}
