//! Performance 診断ログの読み取り用形式。
//!
//! Snowfairy / GPUI のUI性能を記録し、DevTool Performance タブで表示する。

#[derive(Clone, Debug)]
#[allow(dead_code)]
pub(crate) struct PerformanceEntry {
    /// モノトニックなシーケンス番号。
    pub sequence: u64,
    pub occurred_at: std::time::Instant,
    /// ラベル (例: "Frame", "Draw", "UI")。
    pub label: String,
    pub frame_number: Option<u64>,
    pub duration: std::time::Duration,
}
