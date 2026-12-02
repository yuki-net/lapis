use serde::{Deserialize, Serialize};

use super::workspace_view::ConversationViewState;

/// Hostが保持する表示状態。revisionは同時更新の検出に使う。
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct VersionedViewState {
    pub revision: u64,
    pub view: Option<ConversationViewState>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ViewUpdateError {
    Conflict { expected: u64, actual: u64 },
    RevisionOverflow,
}

impl VersionedViewState {
    /// 未登録状態だけがrevision 0で、更新済み状態には必ず表示値がある。
    pub fn is_consistent(&self) -> bool {
        (self.revision == 0) == self.view.is_none()
    }

    /// 呼出元が参照したrevisionから変化していない場合だけ更新する。
    pub fn update(
        &mut self,
        expected: u64,
        view: ConversationViewState,
    ) -> Result<u64, ViewUpdateError> {
        if expected != self.revision {
            return Err(ViewUpdateError::Conflict {
                expected,
                actual: self.revision,
            });
        }
        let revision = self
            .revision
            .checked_add(1)
            .ok_or(ViewUpdateError::RevisionOverflow)?;
        self.view = Some(view);
        self.revision = revision;
        Ok(revision)
    }
}
