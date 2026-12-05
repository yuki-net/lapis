use super::*;

impl BackendState {
    pub(super) fn snapshot(
        &mut self,
        session: &BackendSession,
    ) -> Result<(ResponseBody, Vec<PublishedEvent>), BackendStateError> {
        let workspace = self.workspace_mut(session)?;
        let documents = workspace
            .documents
            .values()
            .map(|document| document::document_snapshot(workspace, document))
            .collect::<Result<Vec<_>, _>>()?;
        Ok((
            ResponseBody::SnapshotResync(SnapshotResponse {
                snapshot: WorkspaceSnapshot {
                    event_watermark: workspace.events.watermark(),
                    workspace: workspace.summary.clone(),
                    documents,
                },
            }),
            Vec::new(),
        ))
    }

    pub(super) fn require_workspace(
        &self,
        session: &BackendSession,
        workspace_id: &WorkspaceId,
    ) -> Result<(), BackendStateError> {
        if &session.workspace_id == workspace_id {
            Ok(())
        } else {
            Err(BackendStateError::WorkspaceDenied)
        }
    }

    pub(crate) fn require_connected(
        &self,
        session: &BackendSession,
    ) -> Result<(), BackendStateError> {
        match self.connected_sessions.get(&session.session_id) {
            Some(workspace_id) if workspace_id == &session.workspace_id => Ok(()),
            _ => Err(BackendStateError::WorkspaceNotConnected),
        }
    }

    pub(crate) fn has_connected_session(&self, session_id: &SessionId) -> bool {
        self.connected_sessions.contains_key(session_id)
    }

    pub(super) fn workspace(
        &self,
        session: &BackendSession,
    ) -> Result<&WorkspaceState, BackendStateError> {
        self.workspaces
            .get(&session.workspace_id)
            .ok_or(BackendStateError::WorkspaceNotFound)
    }

    pub(super) fn workspace_mut(
        &mut self,
        session: &BackendSession,
    ) -> Result<&mut WorkspaceState, BackendStateError> {
        self.workspaces
            .get_mut(&session.workspace_id)
            .ok_or(BackendStateError::WorkspaceNotFound)
    }

    pub(super) fn allocate_document_id(&mut self) -> Result<DocumentId, BackendStateError> {
        let value = self.next_document_id;
        self.next_document_id = self
            .next_document_id
            .checked_add(1)
            .ok_or(BackendStateError::CounterOverflow)?;
        DocumentId::try_new(format!(
            "document-{}-{}-{value}",
            std::process::id(),
            self.document_epoch
        ))
        .map_err(|_| BackendStateError::CounterOverflow)
    }

    /// Adapter が監視したファイルの変化を event へ変換する。
    /// 変化は1回の Runtime loop でまとめて1 event にする。
    pub(crate) fn poll_external_changes(
        &mut self,
    ) -> Result<Vec<PublishedEvent>, BackendStateError> {
        let mut published = Vec::new();
        for workspace in self.workspaces.values_mut() {
            let workspace_id = workspace.summary.workspace_id.clone();
            if take_changed(&mut workspace.file_changes) {
                published.push(workspace.publish(EventBody::FilesChanged {
                    workspace_id: workspace_id.clone(),
                })?);
            }
        }
        Ok(published)
    }

    /// Host の Terminal が観測した状態変化を Workspace の event へ変換する。
    ///
    /// 要求への応答ではなく購読中の全 Session へ配る。Workspace が消えた後の
    /// 遅れた出力は捨てる。
    pub(crate) fn poll_terminal_output(&mut self) -> Vec<PublishedEvent> {
        let Some(outputs) = &self.terminal_outputs else {
            return Vec::new();
        };
        let mut published = Vec::new();
        for output in outputs.try_iter().take(MAX_TERMINAL_OUTPUTS_PER_POLL) {
            let Ok(workspace_id) = WorkspaceId::try_new(&output.workspace) else {
                continue;
            };
            if self.require_available_workspace(&workspace_id).is_err() {
                continue;
            }
            let Some(workspace) = self.workspaces.get_mut(&workspace_id) else {
                continue;
            };
            let Ok(event) = workspace.publish(EventBody::TerminalOutput {
                workspace_id: workspace_id.clone(),
                terminal_id: output.terminal_id,
                event: output.event,
            }) else {
                continue;
            };
            published.push(event);
        }
        published
    }
}
