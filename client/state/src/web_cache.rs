//! Workspace ごとに保持するクライアント複製と、離れていた間の差分の反映。
//!
//! これは先読みキャッシュではなく、Workspace 切替で離れた間の表示状態を戻すための
//! 複製キャッシュである。決定事項:
//!
//! - 寿命はページの生存中だけ。未送信のローカル変更を含むため永続化はしない。
//! - 上限は接続先 Host が持つ Workspace 数（`web_host::connect` が設定する）で、
//!   切替え先がすべて保持できれば復帰は常に複製から始まる。
//! - 上限を超えた分は最も古いものから破棄し、破棄した Workspace への復帰は
//!   snapshot からの全面作り直しで代替する（`WorkspaceCache::insert` の返り値）。
//!   そのため「snapshot から作り直す復帰」の経路は残す。
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use std::collections::VecDeque;

use protocol_types::document::ExternalChange;
use protocol_types::editor_core::WorkspaceId;
use protocol_wire::{DocumentExternalChange, DocumentSnapshot, WorkspaceSnapshot};

use crate::web_replica::{DocumentState, Replica, document_from_snapshot, owner_of};

pub(crate) struct CachedWorkspace {
    pub(crate) replica: Replica,
}

/// Workspace ごとの複製を古い順に保持し、上限を超えた分を破棄する。
///
/// 破棄した Workspace へ戻るときは、保持が無いため snapshot から作り直す。
pub(crate) struct WorkspaceCache {
    entries: VecDeque<CachedWorkspace>,
    limit: usize,
}

impl WorkspaceCache {
    pub(crate) const fn new(limit: usize) -> Self {
        Self {
            entries: VecDeque::new(),
            limit: if limit == 0 { 1 } else { limit },
        }
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// 保持済みの複製を取り出す。取り出した Workspace は再度 insert するまで保持されない。
    pub(crate) fn take(&mut self, workspace: &WorkspaceId) -> Option<CachedWorkspace> {
        let index = self
            .entries
            .iter()
            .position(|entry| &entry.replica.workspace == workspace)?;
        self.entries.remove(index)
    }

    /// 複製を保持する。同じ Workspace の古い保持は置き換える。
    ///
    /// 上限を超えた場合は最も古い保持を返す。
    pub(crate) fn insert(&mut self, workspace: CachedWorkspace) -> Option<CachedWorkspace> {
        if let Some(index) = self
            .entries
            .iter()
            .position(|entry| entry.replica.workspace == workspace.replica.workspace)
        {
            self.entries.remove(index);
        }
        self.entries.push_back(workspace);
        if self.entries.len() > self.limit {
            self.entries.pop_front()
        } else {
            None
        }
    }
}

/// `snapshot.resync` で生じた変更の種類。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct SnapshotDelta {
    pub(crate) documents: bool,
}

/// `snapshot.resync` の結果を保持済みの複製へ反映する。
///
pub(crate) fn apply_snapshot(replica: &mut Replica, snapshot: &WorkspaceSnapshot) -> SnapshotDelta {
    let mut delta = SnapshotDelta::default();
    for document in &snapshot.documents {
        let changed = apply_document(replica, document);
        delta.documents |= changed;
    }
    delta
}

fn apply_document(replica: &mut Replica, snapshot: &DocumentSnapshot) -> bool {
    let Some(state) = replica
        .documents
        .values_mut()
        .find(|state| state.host.as_ref() == Some(&snapshot.document_id))
    else {
        return false;
    };
    let owner = owner_of(snapshot);
    // 未送信のローカル変更がある場合は、snapshot で上書きしない。
    if state.document.content_for_save() != state.acked {
        // Host 側の revision と owner がローカル編集の基準から動いていれば、
        // 上書きせずに競合として記録する。ローカル本文は復旧できるよう保持する。
        let conflict = snapshot.revision != state.host_revision || snapshot.content != state.acked;
        // 競合していなくても、外部変更の状態は Snapshot から復旧する。
        // 競合している場合は Host の本文で置き換えていないことを Modified で示す。
        let external_change = if conflict {
            match snapshot.external_change {
                DocumentExternalChange::Unchanged => ExternalChange::Modified,
                change => model_external_change(change),
            }
        } else {
            model_external_change(snapshot.external_change)
        };
        let mut changed = state.external_change != external_change;
        state.external_change = external_change;
        changed |= state.owner != owner;
        state.owner = owner;
        // host_revision と acked はローカル編集の基準なので、競合中は更新しない。
        return changed;
    }
    let document = document_from_snapshot(snapshot, state.path.clone());
    let external_change = model_external_change(snapshot.external_change);
    let changed = state.document != document
        || state.host_revision != snapshot.revision
        || state.owner != owner
        || state.external_change != external_change;
    state.document = document;
    state.acked = snapshot.content.clone();
    state.host_revision = snapshot.revision;
    state.loaded = true;
    state.external_change = external_change;
    state.owner = owner;
    changed
}

/// `document.inspect` の結果を状態へ反映する。
///
/// `preserve_local` が true で未送信のローカル変更がある場合は本文を保持し、
/// Host 側の変更を外部変更（競合）として記録する。false の場合は Host を正本とする。
pub(crate) fn apply_inspection(
    state: &mut DocumentState,
    snapshot: &DocumentSnapshot,
    preserve_local: bool,
) -> bool {
    let owner = owner_of(snapshot);
    if preserve_local && state.document.content_for_save() != state.acked {
        // Host の本文が編集基準から動いている場合だけ競合として補正する。
        let conflict = snapshot.revision != state.host_revision || snapshot.content != state.acked;
        let external_change =
            if conflict && snapshot.external_change == DocumentExternalChange::Unchanged {
                ExternalChange::Modified
            } else {
                model_external_change(snapshot.external_change)
            };
        let mut changed = state.external_change != external_change;
        state.external_change = external_change;
        changed |= state.owner != owner;
        state.owner = owner;
        // acked と host_revision はローカル編集の基準なので更新しない。
        return changed;
    }
    let document = document_from_snapshot(snapshot, state.path.clone());
    let external_change = model_external_change(snapshot.external_change);
    let changed = state.document != document
        || state.acked != snapshot.content
        || state.host_revision != snapshot.revision
        || state.owner != owner
        || state.external_change != external_change;
    state.document = document;
    state.acked = snapshot.content.clone();
    state.host_revision = snapshot.revision;
    state.loaded = true;
    state.external_change = external_change;
    state.owner = owner;
    changed
}

fn model_external_change(change: DocumentExternalChange) -> ExternalChange {
    match change {
        DocumentExternalChange::Unchanged => ExternalChange::Unchanged,
        DocumentExternalChange::Modified => ExternalChange::Modified,
        DocumentExternalChange::Deleted => ExternalChange::Deleted,
    }
}

/// 保持済みの複製を、変更の有無を問わず1つの文書状態として組み立てる。
///
/// テストと、保持を破棄した場合の snapshot 復帰の境界をそろえるために使う。
#[cfg(test)]
pub(crate) fn cached_document<'a>(
    replica: &'a Replica,
    host: &protocol_wire::DocumentId,
) -> Option<&'a crate::web_replica::DocumentState> {
    replica
        .documents
        .values()
        .find(|state| state.host.as_ref() == Some(host))
}

#[cfg(test)]
mod tests;
