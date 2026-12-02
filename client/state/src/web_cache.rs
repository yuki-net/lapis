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

use types::document::ExternalChange;
use types::editor_core::WorkspaceId;
use wire::{DocumentExternalChange, DocumentSnapshot, WorkspaceSnapshot};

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
    host: &wire::DocumentId,
) -> Option<&'a crate::web_replica::DocumentState> {
    replica
        .documents
        .values()
        .find(|state| state.host.as_ref() == Some(host))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use types::document::{Document, Encoding, Revision};
    use types::editor_core::{DocumentId, SessionId, WorkspaceId};
    use wire::{
        DocumentEncoding, DocumentId as ApiDocumentId, EventSequence, Revision as ApiRevision,
        SessionId as ApiSessionId, WorkspaceId as ApiWorkspaceId, WorkspaceSummary,
    };

    use super::*;
    use crate::web_replica::{DocumentState, ROOT};

    fn workspace(value: &str) -> WorkspaceId {
        WorkspaceId::new(value)
    }

    fn cached(id: &WorkspaceId, text: &str) -> CachedWorkspace {
        let mut replica = Replica::new(id.clone(), Vec::new(), Some(SessionId::new("session")));
        replica.next = 7;
        replica.documents.insert(
            DocumentId::new("web-1"),
            DocumentState {
                host: Some(ApiDocumentId::try_new("document-1").unwrap()),
                path: Some(PathBuf::from(ROOT).join("README.md")),
                document: Document::from_snapshot(
                    Some(PathBuf::from(ROOT).join("README.md")),
                    text.to_owned(),
                    Encoding::Utf8,
                    Revision::new(1),
                    false,
                ),
                acked: text.to_owned(),
                host_revision: ApiRevision::new(1),
                loaded: true,
                external_change: ExternalChange::Unchanged,
                owner: None,
            },
        );
        CachedWorkspace { replica }
    }

    fn wire_document(content: &str) -> DocumentSnapshot {
        DocumentSnapshot {
            document_id: ApiDocumentId::try_new("document-1").unwrap(),
            workspace_id: ApiWorkspaceId::try_new("workspace-a").unwrap(),
            path: Some(
                types::workspace::WorkspaceRelativePath::from_path(std::path::Path::new(
                    "README.md",
                ))
                .unwrap(),
            ),
            content: content.to_owned(),
            encoding: DocumentEncoding::Utf8,
            revision: ApiRevision::new(2),
            dirty: false,
            can_undo: false,
            can_redo: false,
            external_change: DocumentExternalChange::Unchanged,
            owner: None,
        }
    }

    fn snapshot(documents: Vec<DocumentSnapshot>) -> WorkspaceSnapshot {
        WorkspaceSnapshot {
            event_watermark: EventSequence::new(3),
            workspace: WorkspaceSummary {
                workspace_id: ApiWorkspaceId::try_new("workspace-a").unwrap(),
                name: "Workspace A".to_owned(),
            },
            documents,
        }
    }

    #[test]
    fn restored_replica_is_reused_and_catches_up_with_delta_resync() {
        let workspace = workspace("workspace-a");
        let mut cache = WorkspaceCache::new(4);
        cache.insert(cached(&workspace, "before"));

        let restored = cache.take(&workspace).expect("保持した複製を復元できる");
        assert!(cache.take(&workspace).is_none());
        let mut replica = restored.replica;
        // 復元直後は保持していた表示状態がそのまま使える。
        assert_eq!(
            cached_document(&replica, &ApiDocumentId::try_new("document-1").unwrap())
                .unwrap()
                .document
                .content_for_save(),
            "before"
        );
        assert_eq!(replica.next, 7);

        // 離れていた間の差分だけを snapshot.resync で反映する。
        let changed = apply_snapshot(&mut replica, &snapshot(vec![wire_document("after")]));

        assert!(changed.documents);
        let state =
            cached_document(&replica, &ApiDocumentId::try_new("document-1").unwrap()).unwrap();
        assert_eq!(state.document.content_for_save(), "after");
        assert_eq!(state.acked, "after");
        assert_eq!(state.host_revision, ApiRevision::new(2));
        assert_eq!(replica.next, 7);
    }

    #[test]
    fn resync_notifies_when_only_the_external_change_differs() {
        let workspace = workspace("workspace-a");
        let mut replica = cached(&workspace, "text").replica;
        let mut remote = wire_document("text");
        remote.revision = ApiRevision::new(1);
        remote.external_change = DocumentExternalChange::Modified;

        let delta = apply_snapshot(&mut replica, &snapshot(vec![remote]));

        // 本文・revision・owner が同じでも、外部変更の状態は Editor に通知する。
        assert!(delta.documents);
        let state =
            cached_document(&replica, &ApiDocumentId::try_new("document-1").unwrap()).unwrap();
        assert_eq!(state.document.content_for_save(), "text");
        assert_eq!(state.host_revision, ApiRevision::new(1));
        assert_eq!(state.external_change, ExternalChange::Modified);
    }

    #[test]
    fn resync_restores_external_change_for_unsent_local_changes() {
        let workspace = workspace("workspace-a");
        let mut replica = cached(&workspace, "before").replica;
        {
            let state = replica.documents.values_mut().next().unwrap();
            state.document = Document::from_snapshot(
                state.path.clone(),
                "local edit".to_owned(),
                Encoding::Utf8,
                Revision::new(2),
                true,
            );
        }
        let mut remote = wire_document("before");
        remote.revision = ApiRevision::new(1);
        remote.external_change = DocumentExternalChange::Modified;

        let delta = apply_snapshot(&mut replica, &snapshot(vec![remote]));

        assert!(delta.documents);
        let state =
            cached_document(&replica, &ApiDocumentId::try_new("document-1").unwrap()).unwrap();
        // 本文と revision が編集基準と同じでも、外部変更の状態は Snapshot から反映する。
        assert_eq!(state.document.content_for_save(), "local edit");
        assert_eq!(state.acked, "before");
        assert_eq!(state.host_revision, ApiRevision::new(1));
        assert_eq!(state.external_change, ExternalChange::Modified);
    }

    #[test]
    fn resync_keeps_unsent_local_changes_and_records_conflict() {
        let workspace = workspace("workspace-a");
        let mut replica = cached(&workspace, "before").replica;
        {
            let state = replica.documents.values_mut().next().unwrap();
            state.document = Document::from_snapshot(
                state.path.clone(),
                "local edit".to_owned(),
                Encoding::Utf8,
                Revision::new(2),
                true,
            );
        }

        let delta = apply_snapshot(&mut replica, &snapshot(vec![wire_document("remote")]));

        assert!(delta.documents, "競合した文書は Editor にも通知する");
        let state =
            cached_document(&replica, &ApiDocumentId::try_new("document-1").unwrap()).unwrap();
        // Host の本文で上書きせず、未送信のローカル編集を復旧できる形で残す。
        assert_eq!(state.document.content_for_save(), "local edit");
        assert_eq!(state.acked, "before");
        // 古い revision を保存の基準として保持し、競合を外部変更として記録する。
        assert_eq!(state.host_revision, ApiRevision::new(1));
        assert_eq!(state.external_change, ExternalChange::Modified);
    }

    #[test]
    fn resync_records_the_host_owner_for_unsent_local_changes() {
        let workspace = workspace("workspace-a");
        let mut replica = cached(&workspace, "before").replica;
        {
            let state = replica.documents.values_mut().next().unwrap();
            state.document = Document::from_snapshot(
                state.path.clone(),
                "local edit".to_owned(),
                Encoding::Utf8,
                Revision::new(2),
                true,
            );
        }
        let mut remote = wire_document("remote");
        remote.owner = Some(ApiSessionId::try_new("session-2").unwrap());

        apply_snapshot(&mut replica, &snapshot(vec![remote]));

        let state =
            cached_document(&replica, &ApiDocumentId::try_new("document-1").unwrap()).unwrap();
        // Host 側で編集権が移っていても、ローカル編集を失わずに owner を記録する。
        assert_eq!(state.document.content_for_save(), "local edit");
        assert_eq!(state.owner, Some(SessionId::new("session-2")));
        assert_eq!(state.external_change, ExternalChange::Modified);
    }

    #[test]
    fn inspection_preserves_unsent_local_changes_and_records_conflict() {
        let workspace = workspace("workspace-a");
        let mut replica = cached(&workspace, "before").replica;
        let state = replica.documents.values_mut().next().unwrap();
        state.document = Document::from_snapshot(
            state.path.clone(),
            "local edit".to_owned(),
            Encoding::Utf8,
            Revision::new(2),
            true,
        );

        assert!(apply_inspection(state, &wire_document("remote"), true));

        assert_eq!(state.document.content_for_save(), "local edit");
        assert_eq!(state.acked, "before");
        assert_eq!(state.host_revision, ApiRevision::new(1));
        assert_eq!(state.external_change, ExternalChange::Modified);
    }

    #[test]
    fn inspection_replaces_a_clean_document_with_host_content() {
        let workspace = workspace("workspace-a");
        let mut replica = cached(&workspace, "before").replica;
        let state = replica.documents.values_mut().next().unwrap();

        assert!(apply_inspection(state, &wire_document("remote"), true));

        assert_eq!(state.document.content_for_save(), "remote");
        assert_eq!(state.acked, "remote");
        assert_eq!(state.host_revision, ApiRevision::new(2));
        assert_eq!(state.external_change, ExternalChange::Unchanged);
    }

    #[test]
    fn inspection_keeps_unsent_local_changes_with_host_unchanged() {
        let workspace = workspace("workspace-a");
        let mut replica = cached(&workspace, "before").replica;
        let state = replica.documents.values_mut().next().unwrap();
        state.document = Document::from_snapshot(
            state.path.clone(),
            "local edit".to_owned(),
            Encoding::Utf8,
            Revision::new(2),
            true,
        );
        let mut remote = wire_document("before");
        remote.revision = ApiRevision::new(1);

        assert!(!apply_inspection(state, &remote, true));

        assert_eq!(state.document.content_for_save(), "local edit");
        assert_eq!(state.acked, "before");
        assert_eq!(state.host_revision, ApiRevision::new(1));
        assert_eq!(state.external_change, ExternalChange::Unchanged);
    }

    #[test]
    fn inspection_keeps_unsent_local_changes_with_host_deleted() {
        let workspace = workspace("workspace-a");
        let mut replica = cached(&workspace, "before").replica;
        let state = replica.documents.values_mut().next().unwrap();
        state.document = Document::from_snapshot(
            state.path.clone(),
            "local edit".to_owned(),
            Encoding::Utf8,
            Revision::new(2),
            true,
        );
        let mut remote = wire_document("before");
        remote.revision = ApiRevision::new(1);
        remote.external_change = DocumentExternalChange::Deleted;

        assert!(apply_inspection(state, &remote, true));

        assert_eq!(state.document.content_for_save(), "local edit");
        assert_eq!(state.acked, "before");
        assert_eq!(state.host_revision, ApiRevision::new(1));
        assert_eq!(state.external_change, ExternalChange::Deleted);
    }

    #[test]
    fn inspection_preserves_host_deleted_state() {
        let workspace = workspace("workspace-a");
        let mut replica = cached(&workspace, "before").replica;
        let state = replica.documents.values_mut().next().unwrap();
        let mut remote = wire_document("before");
        remote.revision = ApiRevision::new(1);
        remote.external_change = DocumentExternalChange::Deleted;

        assert!(apply_inspection(state, &remote, true));

        assert_eq!(state.external_change, ExternalChange::Deleted);
    }

    #[test]
    fn forced_inspection_replaces_unsent_local_changes() {
        let workspace = workspace("workspace-a");
        let mut replica = cached(&workspace, "before").replica;
        let state = replica.documents.values_mut().next().unwrap();
        state.document = Document::from_snapshot(
            state.path.clone(),
            "local edit".to_owned(),
            Encoding::Utf8,
            Revision::new(2),
            true,
        );

        assert!(apply_inspection(state, &wire_document("remote"), false));

        // reload / discard は Host を正本としてローカル編集を置き換える。
        assert_eq!(state.document.content_for_save(), "remote");
        assert_eq!(state.acked, "remote");
        assert_eq!(state.host_revision, ApiRevision::new(2));
        assert_eq!(state.external_change, ExternalChange::Unchanged);
    }

    #[test]
    fn cache_evicts_the_oldest_workspace_beyond_the_limit() {
        let first = workspace("workspace-a");
        let second = workspace("workspace-b");
        let third = workspace("workspace-c");
        let mut cache = WorkspaceCache::new(2);

        assert!(cache.insert(cached(&first, "a")).is_none());
        assert!(cache.insert(cached(&second, "b")).is_none());
        let evicted = cache
            .insert(cached(&third, "c"))
            .expect("上限超過を破棄する");

        assert_eq!(evicted.replica.workspace, first);
        assert_eq!(cache.len(), 2);
        assert!(
            cache.take(&first).is_none(),
            "破棄した Workspace は snapshot 復帰になる"
        );
        assert!(cache.take(&second).is_some());
        assert!(cache.take(&third).is_some());
    }

    #[test]
    fn rollback_can_return_a_restored_replica_without_losing_the_other_entries() {
        let first = workspace("workspace-a");
        let second = workspace("workspace-b");
        let mut cache = WorkspaceCache::new(4);

        cache.insert(cached(&first, "a"));
        let restored = cache.take(&second).unwrap_or_else(|| cached(&second, "b"));
        // rollback では切替先をそのまま戻す。
        cache.insert(restored);

        assert_eq!(cache.len(), 2);
        assert_eq!(
            cached_document(
                &cache.take(&second).unwrap().replica,
                &ApiDocumentId::try_new("document-1").unwrap()
            )
            .unwrap()
            .document
            .content_for_save(),
            "b"
        );
        assert!(cache.take(&first).is_some());
    }
}
