//! Web transport が保持するローカル複製と、wire DTO から UI モデルへの変換。
#![cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]

use std::{collections::HashMap, path::PathBuf};

use std::path::Path;

use protocol_types::document::{Document, DocumentCache, Encoding, ExternalChange, Revision};
use protocol_types::editor_core::{DocumentId, SessionId, WorkspaceId};
use protocol_types::workbench::{SharedWorkspaceView, VersionedViewState, WorkbenchReplica};
use protocol_types::workspace::{FileEntry, FileEntryKind};
use protocol_wire::{
    DocumentEncoding, DocumentId as ApiDocumentId, DocumentSnapshot, Revision as ApiRevision,
    WorkbenchSnapshot, WorkspaceRelativePath,
};

/// Web は Host の OS に依存しない仮想 root を使う。
pub const ROOT: &str = "/Snowfairy Host";

pub(crate) struct Replica {
    pub(crate) workspace: WorkspaceId,
    pub(crate) entries: Vec<FileEntry>,
    pub(crate) documents: HashMap<DocumentId, DocumentState>,
    pub(crate) by_path: HashMap<PathBuf, DocumentId>,
    pub(crate) workbench: WorkbenchReplica,
    pub(crate) next: u64,
    pub(crate) initial: Option<PathBuf>,
    /// この接続の Session。Host の owner と比較して編集可否を決める。
    pub(crate) session: Option<SessionId>,
}

impl Replica {
    pub(crate) fn new(
        workspace: WorkspaceId,
        entries: Vec<FileEntry>,
        session: Option<SessionId>,
    ) -> Self {
        Self {
            workspace,
            entries,
            documents: HashMap::new(),
            by_path: HashMap::new(),
            workbench: WorkbenchReplica::default(),
            next: 1,
            initial: None,
            session,
        }
    }
}

pub(crate) fn cache_of(
    local: &DocumentId,
    document: &Document,
    external_change: ExternalChange,
    owner: Option<&SessionId>,
    session: Option<&SessionId>,
) -> DocumentCache {
    DocumentCache {
        reused: true,
        id: local.clone(),
        document: document.clone(),
        can_undo: document.can_undo(),
        can_redo: document.can_redo(),
        external_change,
        owner: owner.cloned(),
        is_owner: owner
            .zip(session)
            .is_some_and(|(owner, session)| owner == session),
    }
}

/// wire の owner を UI 側の Session に変換する。
pub(crate) fn owner_of(snapshot: &DocumentSnapshot) -> Option<SessionId> {
    snapshot
        .owner
        .as_ref()
        .map(|owner| SessionId::new(owner.as_str()))
}

pub(crate) fn versioned_workbench(snapshot: WorkbenchSnapshot) -> Option<VersionedViewState> {
    let state = VersionedViewState {
        revision: snapshot.revision,
        view: serde_json::from_value(snapshot.view).ok(),
    };
    state.is_consistent().then_some(state)
}

pub(crate) struct DocumentState {
    pub(crate) host: Option<ApiDocumentId>,
    pub(crate) path: Option<PathBuf>,
    pub(crate) document: Document,
    pub(crate) acked: String,
    pub(crate) host_revision: ApiRevision,
    pub(crate) loaded: bool,
    pub(crate) external_change: ExternalChange,
    pub(crate) owner: Option<SessionId>,
}

pub(crate) fn local_id(replica: &mut Replica) -> DocumentId {
    let id = DocumentId::new(format!("web-{}", replica.next));
    replica.next += 1;
    id
}

pub(crate) fn document_from_snapshot(
    snapshot: &DocumentSnapshot,
    path: Option<PathBuf>,
) -> Document {
    Document::from_snapshot(
        path,
        snapshot.content.clone(),
        match snapshot.encoding {
            DocumentEncoding::Utf8 => Encoding::Utf8,
            DocumentEncoding::Utf8Bom => Encoding::Utf8Bom,
            DocumentEncoding::Utf16Le => Encoding::Utf16Le,
            DocumentEncoding::Utf16Be => Encoding::Utf16Be,
        },
        Revision::new(snapshot.revision.number()),
        snapshot.dirty,
    )
}

/// 初回表示の先読み計画。
///
/// `Active` は Workbench 共有状態の active 文書 1 件（本文の byte 上限の対象外）、
/// `Initial` は共有状態が無い場合だけ使う initial 文書（`MAX_PRELOAD_BYTES` の対象）。
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum PreloadPlan {
    Active(PathBuf, WorkspaceRelativePath),
    Initial(PathBuf, WorkspaceRelativePath),
}

/// 初回表示に必要な最小限の先読み対象を選ぶ。
///
/// 共有タブ構成がある場合は active 文書だけを対象にする。それ以外のタブは復元時の
/// `Command::Open` で遅延読み込みするため初回描画には含めない。共有状態が無い場合だけ
/// README.md（無ければ先頭のファイル）を initial 文書として返す。
/// 既に複製へ読み込み済みの path は対象外にする。
pub(crate) fn preload_plan(replica: &Replica) -> Option<PreloadPlan> {
    let shared = replica
        .workbench
        .confirmed()
        .and_then(|state| state.view.as_ref())
        .and_then(|view| view.workspace.as_ref());
    if let Some(shared) = shared {
        return active_document(shared)
            .filter(|(path, _)| !replica.by_path.contains_key(path))
            .map(|(path, relative)| PreloadPlan::Active(path, relative));
    }
    first_file(replica)
        .filter(|(path, _)| !replica.by_path.contains_key(path))
        .map(|(path, relative)| PreloadPlan::Initial(path, relative))
}

/// 共有状態の active 文書。active_path を優先し、無ければ active_document_id に合う開文書を使う。
fn active_document(shared: &SharedWorkspaceView) -> Option<(PathBuf, WorkspaceRelativePath)> {
    let target = |relative: &WorkspaceRelativePath| {
        (Path::new(ROOT).join(relative.as_str()), relative.clone())
    };
    if let Some(active) = &shared.active_path {
        return Some(target(active));
    }
    let id = shared.active_document_id.as_ref()?;
    let document = shared
        .open_documents
        .iter()
        .find(|document| document.document_id.as_ref() == Some(id))?;
    Some(target(document.path.as_ref()?))
}

/// README.md を優先し、無ければ先頭のファイルを initial 文書として選ぶ。
fn first_file(replica: &Replica) -> Option<(PathBuf, WorkspaceRelativePath)> {
    let entry = replica
        .entries
        .iter()
        .find(|entry| {
            entry.kind == FileEntryKind::File && entry.relative_path == Path::new("README.md")
        })
        .or_else(|| {
            replica
                .entries
                .iter()
                .find(|entry| entry.kind == FileEntryKind::File)
        })?;
    let relative = WorkspaceRelativePath::from_path(&entry.relative_path).ok()?;
    Some((entry.path.clone(), relative))
}

pub(crate) fn diff_chars(previous: &str, next: &str) -> (u64, u64, String) {
    let previous_chars: Vec<char> = previous.chars().collect();
    let next_chars: Vec<char> = next.chars().collect();
    let mut start = 0;
    while start < previous_chars.len()
        && start < next_chars.len()
        && previous_chars[start] == next_chars[start]
    {
        start += 1;
    }
    let mut tail = 0;
    while tail < previous_chars.len().saturating_sub(start)
        && tail < next_chars.len().saturating_sub(start)
        && previous_chars[previous_chars.len() - 1 - tail]
            == next_chars[next_chars.len() - 1 - tail]
    {
        tail += 1;
    }
    let end = previous_chars.len() - tail;
    let replacement: String = next_chars[start..next_chars.len() - tail].iter().collect();
    (start as u64, end as u64, replacement)
}

#[cfg(test)]
mod tests {
    use protocol_types::workbench::{
        ConversationViewState, SharedDocumentView, SharedWorkspaceView,
    };

    use super::*;

    fn replica() -> Replica {
        let entries = ["README.md", "src/main.rs"]
            .iter()
            .map(|path| FileEntry {
                path: Path::new(ROOT).join(path),
                depth: 0,
                relative_path: PathBuf::from(path),
                kind: FileEntryKind::File,
            })
            .collect();
        Replica::new(WorkspaceId::new("workspace-a"), entries, None)
    }

    fn shared_document(id: &str, path: &str) -> SharedDocumentView {
        SharedDocumentView {
            document_id: Some(DocumentId::new(id)),
            path: Some(WorkspaceRelativePath::parse(path).unwrap()),
            cursor_char: 0,
            selection_start: 0,
            selection_end: 0,
            scroll_x: 0.0,
            scroll_y: 0.0,
            draft_content: None,
        }
    }

    fn shared_workspace(active_path: Option<&str>, active_id: Option<&str>) -> SharedWorkspaceView {
        SharedWorkspaceView {
            workspace_id: WorkspaceId::new("workspace-a"),
            open_documents: vec![
                shared_document("doc-a", "README.md"),
                shared_document("doc-b", "src/main.rs"),
            ],
            active_path: active_path.map(|path| WorkspaceRelativePath::parse(path).unwrap()),
            active_document_id: active_id.map(DocumentId::new),
        }
    }

    fn open_confirmed(replica: &mut Replica, workspace: Option<SharedWorkspaceView>) {
        replica
            .workbench
            .open(VersionedViewState {
                revision: 1,
                view: Some(ConversationViewState {
                    workspace,
                    ..Default::default()
                }),
            })
            .unwrap();
    }

    fn plan_path(plan: &PreloadPlan) -> (&Path, &str) {
        let (path, relative) = match plan {
            PreloadPlan::Active(path, relative) | PreloadPlan::Initial(path, relative) => {
                (path, relative)
            }
        };
        (path.as_path(), relative.as_str())
    }

    /// 共有タブ構成がある初回表示では active 文書だけを先読みし、他の開文書は読まない。
    #[test]
    fn preload_fetches_only_the_active_document_of_the_shared_view() {
        let mut replica = replica();
        open_confirmed(
            &mut replica,
            Some(shared_workspace(Some("src/main.rs"), None)),
        );

        let plan = preload_plan(&replica).expect("active 文書を先読みする");
        assert!(matches!(plan, PreloadPlan::Active(..)));
        assert_eq!(
            plan_path(&plan),
            (Path::new(ROOT).join("src/main.rs").as_path(), "src/main.rs")
        );
    }

    /// active_path が無ければ active_document_id に合う開文書を使う。
    #[test]
    fn preload_falls_back_to_the_active_document_id() {
        let mut replica = replica();
        open_confirmed(&mut replica, Some(shared_workspace(None, Some("doc-a"))));

        let plan = preload_plan(&replica).unwrap();
        assert_eq!(plan_path(&plan).1, "README.md");
    }

    /// 共有状態に active 文書が無ければ追加の先読みはしない（復元でタブだけ開く）。
    #[test]
    fn preload_skips_when_the_shared_view_has_no_active_document() {
        let mut replica = replica();
        open_confirmed(&mut replica, Some(shared_workspace(None, None)));

        assert_eq!(preload_plan(&replica), None);
    }

    /// 共有状態が無い場合は README.md を initial 文書として先読みする。
    #[test]
    fn preload_without_shared_view_fetches_the_readme_as_initial() {
        let replica = replica();

        let plan = preload_plan(&replica).unwrap();
        assert!(matches!(plan, PreloadPlan::Initial(..)));
        assert_eq!(plan_path(&plan).1, "README.md");
    }

    /// 共有状態も README も無い場合は先頭のファイルを initial にする。
    #[test]
    fn preload_without_shared_view_falls_back_to_the_first_file() {
        let mut replica = replica();
        replica
            .entries
            .retain(|entry| entry.relative_path != Path::new("README.md"));

        let plan = preload_plan(&replica).unwrap();
        assert!(matches!(plan, PreloadPlan::Initial(..)));
        assert_eq!(plan_path(&plan).1, "src/main.rs");
    }

    /// 読み込み済みの path は再取得しない。
    #[test]
    fn preload_skips_documents_already_in_the_replica() {
        let mut replica = replica();
        open_confirmed(
            &mut replica,
            Some(shared_workspace(Some("src/main.rs"), None)),
        );
        replica.by_path.insert(
            PathBuf::from(ROOT).join("src/main.rs"),
            DocumentId::new("web-1"),
        );

        assert_eq!(preload_plan(&replica), None);
    }

    /// Workbench が未確定なら共有状態とみなさず initial 文書を選ぶ。
    #[test]
    fn preload_without_confirmed_workbench_uses_the_initial_document() {
        let replica = replica();
        let plan = preload_plan(&replica).unwrap();
        assert!(matches!(plan, PreloadPlan::Initial(..)));
    }
}
