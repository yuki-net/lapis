use std::path::PathBuf;

use protocol_types::document::{Document, Encoding, Revision};
use protocol_types::editor_core::{DocumentId, SessionId, WorkspaceId};
use protocol_wire::{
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
            protocol_types::workspace::WorkspaceRelativePath::from_path(std::path::Path::new(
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
    let state = cached_document(&replica, &ApiDocumentId::try_new("document-1").unwrap()).unwrap();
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
    let state = cached_document(&replica, &ApiDocumentId::try_new("document-1").unwrap()).unwrap();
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
    let state = cached_document(&replica, &ApiDocumentId::try_new("document-1").unwrap()).unwrap();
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
    let state = cached_document(&replica, &ApiDocumentId::try_new("document-1").unwrap()).unwrap();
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

    let state = cached_document(&replica, &ApiDocumentId::try_new("document-1").unwrap()).unwrap();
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
