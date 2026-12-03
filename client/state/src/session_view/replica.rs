use protocol_types::editor_core::WorkspaceId;
use protocol_types::workbench::WorkspaceView;

use super::{SessionViewCursor, SessionViewWatch};

/// Host の view state 購読を、platform を問わず同じ規則で適用するレプリカ。
///
/// Web は接続の event pump から直接 event を受け、snapshot は要求の応答で得る。
/// 適用可否と通知順の判定は `SessionViewCursor` に任せ、ここでは購読の開始・
/// 解除と watch への反映だけを行う。
pub struct SessionViewReplica {
    watch: SessionViewWatch,
    cursor: Option<SessionViewCursor>,
}

impl SessionViewReplica {
    pub fn new(watch: SessionViewWatch) -> Self {
        Self {
            watch,
            cursor: None,
        }
    }

    pub fn watch(&self) -> &SessionViewWatch {
        &self.watch
    }

    pub fn workspace(&self) -> Option<&WorkspaceId> {
        self.cursor.as_ref().map(SessionViewCursor::workspace)
    }

    /// 購読応答の snapshot で参加を開始する。`view` が null でも参加は完了する。
    /// 適用済みより古い snapshot は、再接続前の応答が遅れて届いた場合などに
    /// 表示を巻き戻すため適用しない。
    pub fn subscribe_snapshot(
        &mut self,
        workspace: WorkspaceId,
        revision: u64,
        view: Option<WorkspaceView>,
    ) {
        if let Some(cursor) = self.cursor.as_ref()
            && cursor.workspace() == &workspace
            && revision < cursor.applied()
        {
            return;
        }
        if self.workspace() != Some(&workspace) {
            self.cursor = Some(SessionViewCursor::new(workspace.clone(), revision));
        } else if let Some(cursor) = &self.cursor {
            // snapshot は送信の応答ではない。pending は保持したまま revision だけ進める。
            cursor.accept_snapshot(revision);
        }
        if let Some(view) = view {
            self.watch.publish(workspace, revision, view);
        } else {
            self.watch.mark_synced(workspace);
        }
    }

    /// `workspace.view_changed` を適用する。`view` が null の event は内容を持たない。
    pub fn apply_event(
        &mut self,
        workspace: &WorkspaceId,
        revision: u64,
        view: Option<WorkspaceView>,
    ) {
        let Some(cursor) = self.cursor.as_ref() else {
            // 購読前の event は snapshot で追いつくため適用しない。
            return;
        };
        if cursor.workspace() != workspace {
            return;
        }
        if let Some((revision, view)) = cursor.accept_event(revision, view) {
            self.watch.publish(workspace.clone(), revision, view);
        }
    }

    /// 送信する自分の view を記録する。応答より先に自分の更新が event として
    /// 届いても再適用しないため、送信より前に呼ぶ。
    pub fn begin_local(&self, view: &WorkspaceView) {
        if let Some(cursor) = &self.cursor {
            cursor.begin_local(view);
        }
    }

    /// 送信が失敗したとき、記録した自分の view を捨てる。
    pub fn abort_local(&self) {
        if let Some(cursor) = &self.cursor {
            cursor.abort_local();
        }
    }

    /// 自分の送信が受理された revision を、適用済みとして扱う。
    pub fn accept_local(&self, revision: u64) {
        if let Some(cursor) = &self.cursor {
            cursor.accept_local(revision);
        }
    }

    /// 購読を解除した状態へ戻す。表示は古い可能性があるものとして残す。
    pub fn reset(&mut self) {
        self.cursor = None;
        // 再購読の snapshot を確認するまで送信させない。
        self.watch.mark_unsynced();
        self.watch.mark_stale();
    }
}
