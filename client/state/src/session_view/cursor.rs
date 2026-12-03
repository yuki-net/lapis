use std::collections::VecDeque;
use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

use protocol_types::editor_core::WorkspaceId;
use protocol_types::workbench::WorkspaceView;

/// Workspace 単位の購読で共有された view の適用判定。
///
/// `revision` は Host が受理した順で単調に増えるが、Workspace を切り替えると
/// 巻き戻り得るため、Workspace と組で保持する。
pub struct SessionViewCursor {
    workspace: WorkspaceId,
    /// 適用済み、または自分が受理させた revision。これ以下は再適用しない。
    applied: AtomicU64,
    /// 自分の送信が受理された revision。同じ revision の event は自分の更新の
    /// 巡回なので内容を再適用しない。
    local_revisions: Mutex<VecDeque<u64>>,
    /// 送信したが、まだ応答を受け取っていない自分の view。Host は応答より先に
    /// event を配り得るため、その event を revision ではなく値で照合する。
    /// 応答を受けた時点で revision の記録へ移す。
    pending: Mutex<VecDeque<WorkspaceView>>,
}

/// 自分の送信として覚えておく revision の上限。
///
/// 応答待ち（`pending`）には適用しない。応答待ちは送信キュー上の件数までしか
/// 増えず、切り捨てると応答との対応がずれて自分の echo を再適用するため。
const MAX_LOCAL_ENTRIES: usize = 16;

impl SessionViewCursor {
    pub fn new(workspace: WorkspaceId, revision: u64) -> Self {
        Self {
            workspace,
            applied: AtomicU64::new(revision),
            local_revisions: Mutex::new(VecDeque::new()),
            pending: Mutex::new(VecDeque::new()),
        }
    }

    pub fn workspace(&self) -> &WorkspaceId {
        &self.workspace
    }

    pub fn applied(&self) -> u64 {
        self.applied.load(Ordering::Acquire)
    }

    /// これから送る自分の view を記録する。送信より前に呼ぶ。応答より先に自分の
    /// 更新が event として届いても、値を照合して再適用しないため。
    ///
    /// 応答待ちの記録は件数で切り捨てない。切り捨てると、消えた送信の応答が
    /// 次の送信の記録を先頭から消費し、その echo を自分の更新と判定できなくなる。
    /// 応答待ちは送信キューに載っている件数までしか増えず、応答または
    /// `abort_local` で必ず 1 件ずつ減る。
    pub fn begin_local(&self, view: &WorkspaceView) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.push_back(view.clone());
        }
    }

    /// 直前の送信が失敗したため、その記録だけを捨てる。
    /// 失敗した送信は最後に積んだものなので末尾から消す。
    pub fn abort_local(&self) {
        if let Ok(mut pending) = self.pending.lock() {
            pending.pop_back();
        }
    }

    /// snapshot の受理 revision を進める。送信の応答ではないため、`pending` は
    /// 消費しない。再同期の応答待ちに `begin_local` した値は、その event が応答より
    /// 先に届いたときに照合する必要がある。
    pub fn accept_snapshot(&self, revision: u64) {
        self.applied.fetch_max(revision, Ordering::AcqRel);
    }

    /// 自分の送信が受理された revision を、適用済みとして扱う。
    /// 応答は送信順に返るため、対応する記録は先頭から消す。末尾から消すと、
    /// 応答待ちが重なったときに別の送信の記録を落とし、その echo を自分の更新と
    /// 判定できずに再適用してしまう。
    pub fn accept_local(&self, revision: u64) {
        self.applied.fetch_max(revision, Ordering::AcqRel);
        if let Ok(mut pending) = self.pending.lock() {
            pending.pop_front();
        }
        if let Ok(mut revisions) = self.local_revisions.lock() {
            while revisions.len() >= MAX_LOCAL_ENTRIES {
                revisions.pop_front();
            }
            if !revisions.contains(&revision) {
                revisions.push_back(revision);
            }
        }
    }

    /// event を適用対象として受け入れる。重複と巻き戻りは `None` で弾く。
    /// `view` が `None` の event は権限で伏せられているため内容は適用しない。
    /// 自分の送信が戻ってきた event も内容を再適用しない。
    pub fn accept_event(
        &self,
        revision: u64,
        view: Option<WorkspaceView>,
    ) -> Option<(u64, WorkspaceView)> {
        if revision <= self.applied.load(Ordering::Acquire) {
            return None;
        }
        self.applied.store(revision, Ordering::Release);
        let view = view?;
        if self.is_local(revision, &view) {
            return None;
        }
        Some((revision, view))
    }

    /// 自分の更新か。応答待ちの値と一致すれば自分の更新とみなす。
    /// 応答済みの revision と一致する場合も自分の更新。
    ///
    /// ここでは記録を消費しない。echo が応答より先に届いた場合に消費すると、
    /// 続く `accept_local` の `pop_front` が別の送信の記録を消してしまい、
    /// その echo を自分の更新と判定できなくなる。削除は `accept_local` だけで行う。
    fn is_local(&self, revision: u64, view: &WorkspaceView) -> bool {
        let accepted = self.local_revisions.lock().is_ok_and(|mut revisions| {
            match revisions.iter().position(|&own| own == revision) {
                Some(index) => {
                    revisions.remove(index);
                    true
                }
                None => false,
            }
        });
        if accepted {
            return true;
        }
        self.pending
            .lock()
            .is_ok_and(|pending| pending.iter().any(|own| own == view))
    }
}
