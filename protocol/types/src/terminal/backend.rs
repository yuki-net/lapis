//! Terminal 拡張の `TerminalBackend` port。
//!
//! 参照側は crate `types` の `terminal` モジュールとして参照する。

use crate::terminal::{
    TerminalDelta, TerminalError, TerminalEvent, TerminalId, TerminalInput, TerminalProfileId,
    TerminalProfiles, TerminalSnapshot,
};

pub trait TerminalBackend: Send + Sync {
    fn start(
        &self,
        cwd: &std::path::Path,
        columns: u16,
        rows: u16,
    ) -> Result<TerminalId, TerminalError>;
    /// 指定された profile で Terminal を開始する。`None` は Host の既定 profile。
    fn start_profile(
        &self,
        cwd: &std::path::Path,
        columns: u16,
        rows: u16,
        profile: Option<&TerminalProfileId>,
    ) -> Result<TerminalId, TerminalError> {
        if profile.is_some() {
            return Err(TerminalError::new("この接続ではprofileを指定できません"));
        }
        self.start(cwd, columns, rows)
    }
    /// Host が許可する profile 一覧。未対応の backend は空。
    fn profiles(&self, _cwd: &std::path::Path) -> Result<TerminalProfiles, TerminalError> {
        Ok(TerminalProfiles::default())
    }
    fn list(&self, _cwd: &std::path::Path) -> Result<Vec<TerminalSnapshot>, TerminalError> {
        Err(TerminalError::new(
            "この接続ではTerminal一覧を取得できません",
        ))
    }
    fn attach(
        &self,
        _cwd: &std::path::Path,
        _id: &TerminalId,
    ) -> Result<TerminalSnapshot, TerminalError> {
        Err(TerminalError::new(
            "この接続ではTerminalを再アタッチできません",
        ))
    }
    fn input(&self, id: &TerminalId, input: &TerminalInput) -> Result<(), TerminalError>;
    /// Client 視点の resize。画面の反映はイベントで届く。
    fn resize(&self, id: &TerminalId, columns: u16, rows: u16) -> Result<(), TerminalError>;
    /// Host 側エミュレータが resize を適用し、配布する差分を返す。
    ///
    /// 既定実装は差分を生成できない。リモート接続の Client は `resize` だけを使う。
    fn resize_delta(
        &self,
        id: &TerminalId,
        columns: u16,
        rows: u16,
    ) -> Result<TerminalDelta, TerminalError> {
        let _ = (id, columns, rows);
        Err(TerminalError::new(
            "この接続ではTerminalの画面差分を生成できません",
        ))
    }
    /// Host が push した状態変化を取り出す。通信は行わない。
    ///
    /// 出力は接続の event 購読として届くため、ここで Host へ問い合わせない。
    /// 取り出した順に適用し、版が飛んだ場合は `attach` の snapshot で復帰する。
    fn drain(&self, id: &TerminalId) -> Result<Vec<TerminalEvent>, TerminalError>;
    fn terminate(&self, id: &TerminalId) -> Result<(), TerminalError>;
    /// OS の root PID。Resource Manager へ所有ツリーを登録するために使う。
    ///
    /// 別プロセス上の backend など、PID を観測できない実装は `None` を返す。
    fn process_id(&self, id: &TerminalId) -> Option<u32> {
        let _ = id;
        None
    }
    /// この backend を束ねる接続自身の caller id。画面サイズの優先権の owner と
    /// 比較して、自分が優先ウィンドウかを判定する。分からない実装は `None` を返す。
    fn caller_id(&self) -> Option<String> {
        None
    }
    /// 画面サイズの優先権を取得する。他の Session が持っていても奪う。
    fn claim(&self, id: &TerminalId) -> Result<(), TerminalError> {
        let _ = id;
        Err(TerminalError::new(
            "この接続ではTerminalの操作権を取得できません",
        ))
    }
    /// 画面サイズの優先権を手放す。
    fn release(&self, id: &TerminalId) -> Result<(), TerminalError> {
        let _ = id;
        Err(TerminalError::new(
            "この接続ではTerminalの操作権を手放せません",
        ))
    }

    /// 画面や状態が変わったときに通知する。未対応の backend は `None`。
    ///
    /// receiver は 1 度だけ取得できる。UI はこの通知を受けて `drain` を呼ぶ。
    fn changes(&self) -> Option<futures_channel::mpsc::UnboundedReceiver<()>> {
        None
    }
}
