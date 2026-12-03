//! Desktop / Web で異なる同期通知の受け口を集約する port。
//!
//! 変更通知は `SyncNotifications` が `SyncEvent` の列として UI へ届ける。Desktop は
//! watch の blocking 受信を背景 thread に移し、Web は接続の event pump から届く
//! unbounded stream をそのまま使う。送信側（購読開始・解除・公開・復元）の platform 差は
//! `SessionViewHandle` が内側に吸収し、UI は cfg 無しで同じコードを呼ぶ。

use std::pin::Pin;

use futures_channel::mpsc as channel;
use futures_util::stream::{Stream, StreamExt};

#[cfg(not(target_arch = "wasm32"))]
use crate::SessionViewSync;
use crate::{SessionViewWatch, WorkbenchWatch, WorkspaceViewState};
use protocol_types::editor_core::WorkspaceId;

/// 同期元の種類。UI は種類ごとに決まった適用処理を呼ぶ。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SyncEvent {
    /// 他 Client が共有したタブ構成。
    SessionView,
    /// 他 Client が保存した Workbench。
    Workbench,
    /// Host の文書が変わった（Web のみ届く）。
    Documents,
}

/// 共有状態の変更通知を UI へ届ける port。
///
/// Desktop は watch ごとに背景 thread を spawning して blocking 受信し、届いた通知を
/// async channel へ転送する。Web は event pump の unbounded stream を `select_all` で
/// 1つにまとめる。どちらも通知順は元の経路の順序を保つ。
pub struct SyncNotifications {
    events: Pin<Box<dyn Stream<Item = SyncEvent> + Send>>,
}

impl SyncNotifications {
    /// 利用可能な通知源から port を作る。どの通知源も無い場合は `None`。
    ///
    /// `session_view` / `workbench` は有効かどうかの判定に使い、受信経路は platform ごとに
    /// 内側で選ぶ。
    pub fn new(
        session_view: Option<&SessionViewHandle>,
        workbench: Option<WorkbenchWatch>,
    ) -> Option<Self> {
        #[cfg(not(target_arch = "wasm32"))]
        {
            Self::from_watches(session_view.map(|handle| handle.watch().clone()), workbench)
        }
        #[cfg(target_arch = "wasm32")]
        {
            Self::web(session_view.is_some(), workbench.is_some())
        }
    }

    /// 次の通知を待つ。通知源が全て閉じたら `None`。
    pub async fn next(&mut self) -> Option<SyncEvent> {
        self.events.next().await
    }

    /// Desktop: watch の blocking 受信を背景 thread に移し、async channel へ転送する。
    #[cfg(not(target_arch = "wasm32"))]
    fn from_watches(
        session_view: Option<SessionViewWatch>,
        workbench: Option<WorkbenchWatch>,
    ) -> Option<Self> {
        let (sender, receiver) = channel::unbounded();
        let mut sources = 0;
        if let Some(watch) = session_view {
            // 購読は port を作るスレッドで張る。thread を待つ間の通知も取りこぼさない。
            forward_blocking(watch.subscribe(), SyncEvent::SessionView, sender.clone());
            sources += 1;
        }
        if let Some(watch) = workbench {
            forward_blocking(watch.subscribe(), SyncEvent::Workbench, sender.clone());
            sources += 1;
        }
        (sources > 0).then(|| Self {
            events: Box::pin(receiver),
        })
    }

    /// Web: event pump の unbounded stream を1つにまとめる。
    #[cfg(target_arch = "wasm32")]
    fn web(session_view: bool, workbench: bool) -> Option<Self> {
        let session_view = session_view
            .then(crate::web_host::session_view_changes)
            .flatten();
        let workbench = workbench.then(crate::web_host::workbench_changes).flatten();
        let documents = crate::web_host::document_changes();
        merge_streams(session_view, workbench, documents).map(|events| Self { events })
    }
}

/// blocking 受信済みの receiver を背景 thread へ移し、通知を async channel へ転送する。
///
/// 購読は port を作るスレッドで張済みなので、届いた通知は全て転送される。UI 側は
/// `next` で受け、取りこぼしの有無は watch の sequence / revision で判定する。
#[cfg(not(target_arch = "wasm32"))]
fn forward_blocking(
    receiver: std::sync::mpsc::Receiver<u64>,
    event: SyncEvent,
    sender: channel::UnboundedSender<SyncEvent>,
) {
    std::thread::Builder::new()
        .name("snowfairy-sync-notify".to_owned())
        .spawn(move || {
            while receiver.recv().is_ok() {
                if sender.unbounded_send(event).is_err() {
                    return;
                }
            }
        })
        .expect("同期通知の転送 thread を起動できません");
}

/// 複数の unbounded stream を1つの `SyncEvent` 列にまとめる。Web の受信経路の実体で、
/// test では native からも検証する。
#[cfg(any(target_arch = "wasm32", test))]
fn merge_streams(
    session_view: Option<channel::UnboundedReceiver<()>>,
    workbench: Option<channel::UnboundedReceiver<()>>,
    documents: Option<channel::UnboundedReceiver<()>>,
) -> Option<Pin<Box<dyn Stream<Item = SyncEvent> + Send>>> {
    let mut streams: Vec<Pin<Box<dyn Stream<Item = SyncEvent> + Send>>> = Vec::new();
    if let Some(receiver) = session_view {
        streams.push(Box::pin(receiver.map(|_| SyncEvent::SessionView)));
    }
    if let Some(receiver) = workbench {
        streams.push(Box::pin(receiver.map(|_| SyncEvent::Workbench)));
    }
    if let Some(receiver) = documents {
        streams.push(Box::pin(receiver.map(|_| SyncEvent::Documents)));
    }
    if streams.is_empty() {
        return None;
    }
    Some(Box::pin(futures_util::stream::select_all(streams)))
}

/// Workspace の view state 共有のハンドル。platform の差はこの内側に閉じる。
#[derive(Clone)]
pub struct SessionViewHandle {
    inner: SessionViewHandleInner,
}

#[derive(Clone)]
enum SessionViewHandleInner {
    #[cfg(not(target_arch = "wasm32"))]
    Native(std::sync::Arc<SessionViewSync>),
    #[cfg(target_arch = "wasm32")]
    Web(SessionViewWatch),
}

impl SessionViewHandle {
    /// Desktop: 購読 session を包むハンドルを作る。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn new(sync: std::sync::Arc<SessionViewSync>) -> Self {
        Self {
            inner: SessionViewHandleInner::Native(sync),
        }
    }

    /// Web: 接続側の watch を包むハンドルを作る。
    #[cfg(target_arch = "wasm32")]
    pub fn new(watch: SessionViewWatch) -> Self {
        Self {
            inner: SessionViewHandleInner::Web(watch),
        }
    }

    /// 共有状態を読む watch。適用可否の判定はこれ経由で行う。
    pub fn watch(&self) -> &SessionViewWatch {
        match &self.inner {
            #[cfg(not(target_arch = "wasm32"))]
            SessionViewHandleInner::Native(sync) => sync.watch(),
            #[cfg(target_arch = "wasm32")]
            SessionViewHandleInner::Web(watch) => watch,
        }
    }

    /// Workspace を開いたときに購読を開始する。同じ Workspace なら何もしない。
    pub fn open(&self, workspace: &WorkspaceId) -> Result<(), String> {
        match &self.inner {
            #[cfg(not(target_arch = "wasm32"))]
            SessionViewHandleInner::Native(sync) => sync.open(workspace),
            #[cfg(target_arch = "wasm32")]
            SessionViewHandleInner::Web(_) => {
                // Web は接続層に snapshot の取り直しを要求する。応答は watch を
                // 経由して届く。購読の完了前は送信しない（is_synced で判定）。
                let _ = workspace;
                crate::web_host::resync_session_view();
                Ok(())
            }
        }
    }

    /// Workspace を閉じたときや終了時に購読を解除する。
    pub fn close(&self) {
        match &self.inner {
            #[cfg(not(target_arch = "wasm32"))]
            SessionViewHandleInner::Native(sync) => sync.close(),
            #[cfg(target_arch = "wasm32")]
            SessionViewHandleInner::Web(_) => crate::web_host::close_session_view(),
        }
    }

    /// スリープ復帰などで snapshot を取り直して再同期する。
    pub fn resync(&self) -> Result<(), String> {
        match &self.inner {
            #[cfg(not(target_arch = "wasm32"))]
            SessionViewHandleInner::Native(sync) => sync.resync().map(|_| ()),
            #[cfg(target_arch = "wasm32")]
            SessionViewHandleInner::Web(_) => {
                // snapshot の反映は event pump から通知される。ここでは要求だけ出す。
                crate::web_host::resync_session_view();
                Ok(())
            }
        }
    }

    /// 現在のタブ構成を共有へ送る。
    ///
    /// 送信する形への変換は platform ごとに内側で選ぶ。Desktop は cursor 等を含む view を
    /// 送り、Web はタブ構成とアクティブ文書だけを送る（document_id はこの Client の複製
    /// キーで他 Client と対応しないため送らない）。
    pub fn publish_snapshot(&self, snapshot: &WorkspaceViewState) -> Result<(), String> {
        match &self.inner {
            #[cfg(not(target_arch = "wasm32"))]
            SessionViewHandleInner::Native(sync) => {
                let view = snapshot
                    .to_shared_view()
                    .map_err(|error| error.to_string())?;
                sync.publish(view).map(|_| ())
            }
            #[cfg(target_arch = "wasm32")]
            SessionViewHandleInner::Web(_) => {
                let view = snapshot
                    .to_shared_tabs()
                    .map_err(|error| error.to_string())?;
                if crate::web_host::publish_session_view(view) {
                    Ok(())
                } else {
                    Err("Workspace view を共有できません".to_owned())
                }
            }
        }
    }

    /// 接続時に取得した Host の Workbench から UI へ復元するレイアウト。
    /// Desktop は起動時の別経路で復元するため `None`。
    pub fn restore_view() -> Option<protocol_types::workbench::ConversationViewState> {
        #[cfg(target_arch = "wasm32")]
        {
            crate::web_host::restore_view()
        }
        #[cfg(not(target_arch = "wasm32"))]
        {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::future::FutureExt;
    use std::time::Duration;

    fn sample_view() -> protocol_types::workbench::WorkspaceView {
        protocol_types::workbench::WorkspaceView {
            open_documents: vec![],
            active_path: None,
            active_document_id: Some(protocol_types::editor_core::DocumentId::new("doc-a")),
        }
    }

    /// `next` の結果を executor 無しで取り出す。未準備なら短く待ってリトライする。
    fn recv_event(notifications: &mut SyncNotifications) -> Option<SyncEvent> {
        for _ in 0..200 {
            if let Some(event) = notifications.next().now_or_never().flatten() {
                return Some(event);
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        None
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn native_port_forwards_session_view_then_workbench_in_order() {
        let session_view = SessionViewWatch::new();
        let workbench = WorkbenchWatch::new();
        let mut notifications =
            SyncNotifications::from_watches(Some(session_view.clone()), Some(workbench.clone()))
                .expect("通知源があるのに port が作れません");

        let workspace = WorkspaceId::new("workspace");
        session_view.publish(workspace, 1, sample_view());
        assert_eq!(
            recv_event(&mut notifications),
            Some(SyncEvent::SessionView),
            "session view の通知が最初に届きません"
        );

        workbench.publish(
            2,
            protocol_types::workbench::ConversationViewState::default(),
        );
        assert_eq!(
            recv_event(&mut notifications),
            Some(SyncEvent::Workbench),
            "workbench の通知が session view の後に届きません"
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn native_port_is_none_without_any_source() {
        assert!(SyncNotifications::from_watches(None, None).is_none());
    }

    /// Web 側の merge は unbounded stream の組み合わせなので、native の test でも検証する。
    #[test]
    fn merged_streams_yield_one_event_per_source() {
        let (session_sender, session_receiver) = channel::unbounded();
        let (workbench_sender, workbench_receiver) = channel::unbounded();
        let (document_sender, document_receiver) = channel::unbounded();
        let mut events = merge_streams(
            Some(session_receiver),
            Some(workbench_receiver),
            Some(document_receiver),
        )
        .expect("通知源があるのに stream が作れません");

        let recv = |events: &mut Pin<Box<dyn Stream<Item = SyncEvent> + Send>>| {
            for _ in 0..200 {
                if let Some(event) = events.next().now_or_never().flatten() {
                    return Some(event);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            None
        };

        session_sender.unbounded_send(()).unwrap();
        assert_eq!(recv(&mut events), Some(SyncEvent::SessionView));
        workbench_sender.unbounded_send(()).unwrap();
        assert_eq!(recv(&mut events), Some(SyncEvent::Workbench));
        document_sender.unbounded_send(()).unwrap();
        assert_eq!(recv(&mut events), Some(SyncEvent::Documents));

        assert!(merge_streams(None, None, None).is_none());
    }
}
