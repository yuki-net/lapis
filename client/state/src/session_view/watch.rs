use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
    mpsc,
};

use protocol_types::editor_core::WorkspaceId;
use protocol_types::workbench::WorkspaceView;

/// 別の Client が共有した view state を UI へ渡すための共有スロット。
///
/// `sequence` はこの Client 内での通知順で、未適用の判定に使う。Host の `revision` は
/// Workspace を切り替えると巻き戻り得るため、適用対象は Workspace と組で持つ。
#[derive(Clone, Default)]
pub struct SessionViewWatch {
    sequence: Arc<AtomicU64>,
    slot: Arc<Mutex<Option<(WorkspaceId, u64, WorkspaceView)>>>,
    listeners: Arc<Mutex<Vec<mpsc::Sender<u64>>>>,
    /// snapshot まで受け取った Workspace。参加が済む前に自分の値を送ると、
    /// 共有済みの状態を上書きしてしまうため、送信可否の判断に使う。
    synced: Arc<Mutex<Option<WorkspaceId>>>,
    /// 接続の切断などで、以降の変更を取りこぼした可能性。
    stale: Arc<AtomicBool>,
}

impl SessionViewWatch {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn sequence(&self) -> u64 {
        self.sequence.load(Ordering::Acquire)
    }

    /// 新しい通知を受け取る。UI は blocking 受信を worker thread へ任せる。
    pub fn subscribe(&self) -> mpsc::Receiver<u64> {
        let (sender, receiver) = mpsc::channel();
        if let Ok(mut listeners) = self.listeners.lock() {
            listeners.push(sender);
        }
        receiver
    }

    /// 共有状態が最新でない可能性があるか。表示は最後に受信した値のまま。
    pub fn is_stale(&self) -> bool {
        self.stale.load(Ordering::Acquire)
    }

    /// 切断や再同期の失敗で、以降の変更を取りこぼした可能性を記録する。
    /// 次の snapshot・event まで解除しない。
    pub fn mark_stale(&self) {
        if !self.stale.swap(true, Ordering::AcqRel) {
            self.notify();
        }
    }

    /// まだ誰も共有していない snapshot（`view` が null）でも、参加は完了している。
    pub fn mark_synced(&self, workspace: WorkspaceId) {
        if let Ok(mut synced) = self.synced.lock() {
            *synced = Some(workspace);
        }
        if self.stale.swap(false, Ordering::AcqRel) {
            self.notify();
        }
    }

    /// 購読を解除したので、参加の完了を取り消す。再購読するまで送信させない。
    pub fn mark_unsynced(&self) {
        if let Ok(mut synced) = self.synced.lock() {
            *synced = None;
        }
    }

    /// この Workspace の snapshot を一度でも受け取ったか。
    pub fn is_synced(&self, workspace: &WorkspaceId) -> bool {
        self.synced
            .lock()
            .is_ok_and(|synced| synced.as_ref() == Some(workspace))
    }

    fn notify(&self) {
        let sequence = self.sequence();
        if let Ok(mut listeners) = self.listeners.lock() {
            listeners.retain(|listener| listener.send(sequence).is_ok());
        }
    }

    pub(crate) fn publish(&self, workspace: WorkspaceId, revision: u64, view: WorkspaceView) {
        let Ok(mut slot) = self.slot.lock() else {
            return;
        };
        *slot = Some((workspace.clone(), revision, view));
        drop(slot);
        self.mark_synced(workspace);
        // slot の更新後に順序を進める。順序を見た読み手は必ず新しい slot を読める。
        let sequence = self.sequence.fetch_add(1, Ordering::AcqRel) + 1;
        if let Ok(mut listeners) = self.listeners.lock() {
            listeners.retain(|listener| listener.send(sequence).is_ok());
        }
    }

    /// まだ適用していない view を `(sequence, revision, view)` で返す。
    ///
    /// 別の Workspace の値は適用対象外として捨てない。Workspace を戻したときに
    /// 最新値として使えるよう slot には残し、ここでは `None` を返す。
    pub fn take_if_changed(
        &self,
        workspace: &WorkspaceId,
        last: u64,
    ) -> Option<(u64, u64, WorkspaceView)> {
        let sequence = self.sequence();
        if sequence <= last {
            return None;
        }
        let slot = self.slot.lock().ok()?;
        let (owner, revision, view) = slot.as_ref()?;
        (owner == workspace).then(|| (sequence, *revision, view.clone()))
    }
}
