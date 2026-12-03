//! Workspace の request 処理。

use std::sync::atomic::AtomicBool;

use super::*;

/// 検索語の上限。wire の message 上限より小さくし、path 走査へ渡す前に弾く。
const MAX_SEARCH_QUERY_BYTES: usize = 4_096;

impl BackendState {
    pub(super) fn workspace_list(
        &self,
        session: &BackendSession,
    ) -> Result<(ResponseBody, Vec<PublishedEvent>), BackendStateError> {
        if session.list_user_workspaces {
            let mut workspaces: Vec<_> = self
                .workspaces
                .values()
                .map(|workspace| workspace.summary.clone())
                .collect();
            workspaces
                .sort_by(|left, right| left.workspace_id.as_str().cmp(right.workspace_id.as_str()));
            return Ok((
                ResponseBody::WorkspaceList(WorkspaceListResponse { workspaces }),
                Vec::new(),
            ));
        }
        let workspace = self
            .workspaces
            .get(&session.workspace_id)
            .ok_or(BackendStateError::WorkspaceNotFound)?;
        Ok((
            ResponseBody::WorkspaceList(WorkspaceListResponse {
                workspaces: vec![workspace.summary.clone()],
            }),
            Vec::new(),
        ))
    }

    pub(super) fn workspace_connect(
        &mut self,
        session: &BackendSession,
        workspace_id: WorkspaceId,
    ) -> Result<(ResponseBody, Vec<PublishedEvent>), BackendStateError> {
        self.require_workspace(session, &workspace_id)?;
        let workspace = self
            .workspaces
            .get(&workspace_id)
            .ok_or(BackendStateError::WorkspaceNotFound)?;
        let summary = workspace.summary.clone();
        let identity = workspace.identity.clone();
        // 同じ Session は同時に1つの Workspace だけを使う。切替は workspace.close を挟む。
        if self
            .connected_sessions
            .get(&session.session_id)
            .is_some_and(|connected| connected != &workspace_id)
        {
            return Err(BackendStateError::WorkspaceDenied);
        }
        self.connected_sessions
            .insert(session.session_id.clone(), workspace_id);
        Ok((
            ResponseBody::WorkspaceConnect(WorkspaceConnectResponse {
                workspace: summary,
                identity,
            }),
            Vec::new(),
        ))
    }

    pub(super) fn workspace_close(
        &mut self,
        session: &BackendSession,
        workspace_id: WorkspaceId,
    ) -> Result<(ResponseBody, Vec<PublishedEvent>), BackendStateError> {
        self.require_workspace(session, &workspace_id)?;
        // attachment と購読だけを解除し、Session 自体は維持する。
        // 認証・Session の終了は接続断（disconnect）が行う。
        let events = self.release_session_workspace(&session.session_id);
        Ok((
            ResponseBody::WorkspaceClose(WorkspaceCloseResponse { workspace_id }),
            events,
        ))
    }

    pub(super) fn file_tree(
        &self,
        session: &BackendSession,
        path: Option<WorkspaceRelativePath>,
    ) -> Result<(ResponseBody, Vec<PublishedEvent>), BackendStateError> {
        let workspace = self.workspace(session)?;
        let directory = workspace.resolver.resolve_directory(path.as_ref())?;
        let mut entries = workspace
            .files
            .list_children(&directory)?
            .into_iter()
            .map(|entry| {
                let relative = match path.as_ref() {
                    Some(parent) => format!("{}/{}", parent.as_str(), entry.name),
                    None => entry.name.clone(),
                };
                Ok(FileTreeEntry {
                    name: entry.name,
                    path: WorkspaceRelativePath::parse(relative)
                        .map_err(|_| crate::PathSecurityError::InvalidEntry)?,
                    kind: match entry.kind {
                        WorkspaceEntryKind::File => FileTreeKind::File,
                        WorkspaceEntryKind::Directory => FileTreeKind::Directory,
                        WorkspaceEntryKind::Symlink => FileTreeKind::Symlink,
                    },
                })
            })
            .collect::<Result<Vec<_>, BackendStateError>>()?;
        entries.sort_by_key(|entry| entry.name.to_lowercase());
        Ok((
            ResponseBody::FileTree(FileTreeResponse {
                workspace_id: session.workspace_id.clone(),
                path,
                entries,
            }),
            Vec::new(),
        ))
    }

    /// 検索対象を確定する。実際の走査は `PreparedWorkspaceSearch::execute` で
    /// `BackendService` の呼び出し元 thread が行い、単一の runtime worker を塞がない。
    pub(crate) fn prepare_workspace_search(
        &self,
        session: &BackendSession,
        request: protocol_wire::WorkspaceSearchRequest,
    ) -> Result<PreparedWorkspaceSearch, BackendStateError> {
        self.require_workspace(session, &request.workspace_id)?;
        self.require_connected(session)?;
        if request.query.len() > MAX_SEARCH_QUERY_BYTES {
            return Err(BackendStateError::InvalidSearchQuery);
        }
        let workspace = self.workspace(session)?;
        let search = workspace
            .search
            .clone()
            .ok_or(BackendStateError::Unsupported)?;
        Ok(PreparedWorkspaceSearch {
            workspace_id: request.workspace_id,
            root: workspace.resolver.root().to_owned(),
            query: request.query,
            search,
        })
    }
}

/// Worker の外で 1 回の Workspace 検索を実行するための、確定済みの入力。
pub(crate) struct PreparedWorkspaceSearch {
    workspace_id: protocol_wire::WorkspaceId,
    root: std::path::PathBuf,
    query: String,
    search: Arc<dyn WorkspaceSearchBackend>,
}

impl PreparedWorkspaceSearch {
    pub(crate) fn execute(
        &self,
        cancelled: &AtomicBool,
    ) -> Result<protocol_wire::WorkspaceSearchResponse, BackendStateError> {
        let hits = self
            .search
            .search(&self.root, &self.query, cancelled)
            .map_err(|_| BackendStateError::Search)?;
        // backend が root 外や不正な path を返しても wire へは出さない。
        let hits = hits
            .into_iter()
            .filter_map(|hit| {
                let path = WorkspaceRelativePath::from_path(&hit.path).ok()?;
                Some(protocol_wire::WorkspaceSearchHit {
                    path,
                    line: hit.line as u64,
                    utf8_column: hit.utf8_column as u64,
                    preview: hit.preview,
                })
            })
            .collect();
        Ok(protocol_wire::WorkspaceSearchResponse {
            workspace_id: self.workspace_id.clone(),
            hits,
        })
    }
}
