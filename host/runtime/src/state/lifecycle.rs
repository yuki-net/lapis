use super::*;

impl BackendState {
    pub(crate) fn commit_saved_workbench(
        &mut self,
        workspace_id: &WorkspaceId,
        expected: u64,
        saved: protocol_types::workbench::VersionedViewState,
    ) -> Result<PublishedEvent, BackendStateError> {
        let workspace = self
            .workspaces
            .get_mut(workspace_id)
            .ok_or(BackendStateError::WorkspaceNotFound)?;
        if workspace.workbench.revision != expected
            || saved.revision
                != expected
                    .checked_add(1)
                    .ok_or(BackendStateError::CounterOverflow)?
        {
            return Err(BackendStateError::Operation(
                "workbench persistence revision mismatch".into(),
            ));
        }
        workspace
            .events
            .watermark()
            .checked_next()
            .ok_or(BackendStateError::CounterOverflow)?;
        workspace.workbench = saved;
        workspace.publish(EventBody::WorkbenchChanged {
            workspace_id: workspace_id.clone(),
            revision: expected + 1,
        })
    }

    pub fn resource_guard(&self) -> Arc<crate::ResourceGuard> {
        Arc::clone(&self.resources)
    }
    /// Worktree の削除を予約する。使用中なら拒否し、`release_worktree_removal` で解く。
    pub(crate) fn reserve_worktree_removal(
        &mut self,
        root: PathBuf,
    ) -> Result<(), BackendStateError> {
        if self
            .removing_worktrees
            .iter()
            .any(|other| root.starts_with(other) || other.starts_with(&root))
        {
            return Err(BackendStateError::Operation("Worktreeを削除中です".into()));
        }
        for (id, workspace) in &self.workspaces {
            let within = workspace.resolver.root().starts_with(&root);
            if workspace.documents.values().any(|document| {
                (within
                    || document
                        .document
                        .path()
                        .is_some_and(|path| path.starts_with(&root)))
                    && (document.document.is_dirty() || !document.attached_sessions.is_empty())
            }) || within
                && (self
                    .connected_sessions
                    .values()
                    .any(|connected| connected == id)
                    || self.active_operations.get(id).copied().unwrap_or(0) != 0)
            {
                return Err(BackendStateError::Operation("Worktreeが使用中です。文書の未保存変更を保存・退避し、Terminalを終了して作業環境を切り替えてください".into()));
            }
        }
        self.resources
            .reserve(&root)
            .map_err(BackendStateError::Operation)?;
        self.removing_worktrees.insert(root);
        Ok(())
    }

    pub(crate) fn release_worktree_removal(&mut self, root: &std::path::Path) {
        self.removing_worktrees.remove(root);
        self.resources.release(root);
    }

    pub(super) fn require_available_workspace(
        &self,
        id: &WorkspaceId,
    ) -> Result<(), BackendStateError> {
        if self.workspaces.get(id).is_some_and(|workspace| {
            self.removing_worktrees
                .iter()
                .any(|root| workspace.resolver.root().starts_with(root))
        }) {
            return Err(BackendStateError::Operation("Worktreeを削除中です".into()));
        }
        Ok(())
    }

    pub(crate) fn prepare_workspace_operation(
        &mut self,
        session: &BackendSession,
        request: protocol_wire::WorkspaceOperationRequest,
    ) -> Result<PreparedWorkspaceOperation, BackendStateError> {
        self.require_workspace(session, &request.workspace_id)?;
        self.require_connected(session)?;
        self.require_available_workspace(&session.workspace_id)?;
        let workspace = self
            .workspaces
            .get(&session.workspace_id)
            .ok_or(BackendStateError::WorkspaceNotFound)?;
        *self
            .active_operations
            .entry(session.workspace_id.clone())
            .or_default() += 1;
        Ok(PreparedWorkspaceOperation {
            operations: workspace.operations.clone(),
            root: workspace.resolver.root().to_owned(),
            operation: request.operation,
        })
    }

    pub(crate) fn complete_workspace_operation(
        &mut self,
        workspace_id: WorkspaceId,
        changed: bool,
        request_id: protocol_wire::RequestId,
        result: Result<protocol_wire::WorkspaceOperationResponse, BackendStateError>,
    ) -> DispatchOutcome {
        let result = result.and_then(|result| {
            let mut events = Vec::new();
            if changed {
                events.push(
                    self.workspaces
                        .get_mut(&workspace_id)
                        .ok_or(BackendStateError::WorkspaceNotFound)?
                        .publish(EventBody::WorkspaceChanged {
                            workspace_id: workspace_id.clone(),
                        })?,
                );
            }
            Ok((ResponseBody::WorkspaceExecute(result), events))
        });
        match result {
            Ok((body, events)) => DispatchOutcome {
                response: ResponseEnvelope { request_id, body },
                events,
            },
            Err(error) => DispatchOutcome {
                response: ResponseEnvelope {
                    request_id,
                    body: ResponseBody::Error(protocol_error(error)),
                },
                events: Vec::new(),
            },
        }
    }

    pub(crate) fn finish_workspace_operation(&mut self, workspace: &WorkspaceId) {
        if let Some(count) = self.active_operations.get_mut(workspace) {
            *count = count.saturating_sub(1);
        }
    }

    pub(crate) fn relocate_document(
        &mut self,
        source: WorkspaceId,
        destination: WorkspaceId,
        document_id: DocumentId,
        revision: Revision,
        path: WorkspaceRelativePath,
    ) -> Result<Vec<PublishedEvent>, BackendStateError> {
        if source == destination {
            return Err(BackendStateError::WorkspaceDenied);
        }
        self.require_available_workspace(&source)?;
        self.require_available_workspace(&destination)?;
        let source_workspace = self
            .workspaces
            .get(&source)
            .ok_or(BackendStateError::WorkspaceNotFound)?;
        let resource = source_workspace
            .documents
            .get(&document_id)
            .ok_or(BackendStateError::DocumentNotFound)?;
        require_revision(&document_id, revision, resource.revision())?;
        let target = self
            .workspaces
            .get(&destination)
            .ok_or(BackendStateError::WorkspaceNotFound)?;
        let absolute = self.document_target(&destination, &path)?;
        let path = canonical_document_path(&target.resolver, &absolute)?;
        if target.documents.contains_path(&absolute) {
            return Err(::protocol_types::document::DocumentError::conflict(
                "保存先は開いている文書と重複しています",
            )
            .into());
        }
        if target.files.fingerprint(&absolute)?.is_some() {
            return Err(::protocol_types::document::DocumentError::conflict(
                "保存先は既に存在します",
            )
            .into());
        }
        let fingerprint =
            target
                .files
                .write_file(&absolute, &resource.document.encoded_bytes(), None)?;
        let source_workspace = self
            .workspaces
            .get_mut(&source)
            .ok_or(BackendStateError::WorkspaceNotFound)?;
        let mut resource = source_workspace
            .documents
            .remove(&document_id)
            .ok_or(BackendStateError::DocumentNotFound)?;
        if let Some(previous) = resource.document.path() {
            source_workspace.documents.remove_path(previous);
        }
        let closed = source_workspace.publish(EventBody::DocumentClosed {
            document_id: document_id.clone(),
        })?;
        resource.path = Some(path.clone());
        resource.document.mark_saved(absolute.clone(), fingerprint);
        resource.attached_sessions.clear();
        let target = self
            .workspaces
            .get_mut(&destination)
            .ok_or(BackendStateError::WorkspaceNotFound)?;
        let snapshot = resource.snapshot(&destination);
        target.documents.insert_path(absolute, document_id.clone());
        target.documents.insert(document_id, resource);
        let replaced = target.publish(EventBody::DocumentReplaced { document: snapshot })?;
        Ok(vec![closed, replaced])
    }
    pub fn register_workspace(
        &mut self,
        registration: WorkspaceRegistration,
    ) -> Result<(), BackendStateError> {
        if registration.workbench_persistence.is_some() {
            return Err(BackendStateError::Operation(
                "persistent workbench requires BackendService::register_workspace".into(),
            ));
        }
        let workspace_id = registration.workspace_id.clone();
        if self.workspaces.contains_key(&workspace_id) {
            return Err(BackendStateError::DuplicateWorkspace);
        }
        let workspace = WorkspaceState::new(registration)?;
        if self
            .removing_worktrees
            .iter()
            .any(|root| workspace.resolver.root().starts_with(root))
        {
            return Err(BackendStateError::Operation("Worktreeを削除中です".into()));
        }
        self.workspaces.insert(workspace_id, workspace);
        Ok(())
    }
}
