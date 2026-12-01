//! Network 診断ログの読み取り用形式。
//!
//! Snowfairy の論理的な通信操作（Request/Response/Event）を観測し、
//! Network UI がこの型を直接表示する。

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[allow(dead_code)]
pub(crate) enum NetworkType {
    #[default]
    Request,
    Event,
}

impl NetworkType {
    #[allow(dead_code)]
    pub(crate) fn title(self) -> &'static str {
        match self {
            NetworkType::Request => "Request",
            NetworkType::Event => "Event",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[allow(dead_code)]
pub(crate) enum NetworkStatus {
    #[default]
    Pending,
    Ok,
    Error,
}

impl NetworkStatus {
    #[allow(dead_code)]
    pub(crate) fn title(self) -> &'static str {
        match self {
            NetworkStatus::Pending => "Pending",
            NetworkStatus::Ok => "OK",
            NetworkStatus::Error => "Error",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[allow(dead_code)]
pub(crate) enum NetworkTransport {
    #[default]
    Embedded,
    Remote,
}

impl NetworkTransport {
    #[allow(dead_code)]
    pub(crate) fn title(self) -> &'static str {
        match self {
            NetworkTransport::Embedded => "Embedded",
            NetworkTransport::Remote => "Remote",
        }
    }
}

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct NetworkEntry {
    /// モノトニックなシーケンス番号。
    pub sequence: u64,
    pub occurred_at: std::time::Instant,
    pub network_type: NetworkType,
    pub transport: NetworkTransport,
    /// method (例: "workspace.list", "document.open")。
    pub method: String,
    /// request_id (Request/Response の対応付け用)。
    pub request_id: Option<String>,
    pub status: NetworkStatus,
    /// 処理時間 (Request の場合)。
    pub duration: Option<std::time::Duration>,
}
