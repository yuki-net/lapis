use super::*;

impl BackendState {
    pub(in crate::state) fn document_save_as(
        &mut self,
        session: &BackendSession,
        request: protocol_wire::DocumentSaveAsRequest,
    ) -> Result<(ResponseBody, Vec<PublishedEvent>), BackendStateError> {
        let absolute = self.document_target(&session.workspace_id, &request.path)?;
        let workspace = self.workspace_mut(session)?;
        let path = canonical_document_path(&workspace.resolver, &absolute)?;
        let document = workspace.require_attached_document_mut(session, &request.document_id)?;
        require_revision(
            &request.document_id,
            request.base_revision,
            document.revision(),
        )?;
        let previous = document.path.clone();
        if previous.as_ref() == Some(&path) {
            let (_, events) =
                self.document_save(session, request.document_id.clone(), request.base_revision)?;
            let (response, _) = self.document_inspect(session, request.document_id)?;
            let ResponseBody::DocumentInspect(snapshot) = response else {
                unreachable!()
            };
            return Ok((ResponseBody::DocumentSaveAs(snapshot), events));
        }
        if workspace.documents.contains_path(&absolute) {
            return Err(::protocol_types::document::DocumentError::conflict(
                "保存先は開いている文書と重複しています",
            )
            .into());
        }
        if workspace.files.fingerprint(&absolute)?.is_some() {
            return Err(BackendStateError::Document(
                ::protocol_types::document::DocumentError::conflict("保存先は既に存在します"),
            ));
        }
        let resource = workspace
            .documents
            .get_mut(&request.document_id)
            .ok_or(BackendStateError::DocumentNotFound)?;
        let fingerprint =
            workspace
                .files
                .write_file(&absolute, &resource.document.encoded_bytes(), None)?;
        let previous_absolute = resource.document.path().map(ToOwned::to_owned);
        resource.document.mark_saved(absolute.clone(), fingerprint);
        resource.path = Some(path);
        let snapshot = resource.snapshot(&workspace.summary.workspace_id);
        if let Some(previous) = previous_absolute {
            workspace.documents.remove_path(&previous);
        }
        workspace
            .documents
            .insert_path(absolute, request.document_id);
        let event = workspace.publish(EventBody::DocumentReplaced {
            document: snapshot.clone(),
        })?;
        Ok((
            ResponseBody::DocumentSaveAs(DocumentHistoryResponse { document: snapshot }),
            vec![event],
        ))
    }

    pub(in crate::state) fn document_reload(
        &mut self,
        session: &BackendSession,
        document_id: DocumentId,
        base_revision: Revision,
    ) -> Result<(ResponseBody, Vec<PublishedEvent>), BackendStateError> {
        let workspace = self.workspace_mut(session)?;
        let resource = workspace.require_attached_document_mut(session, &document_id)?;
        require_revision(&document_id, base_revision, resource.revision())?;
        if resource.document.is_dirty() {
            return Err(BackendStateError::Document(
                ::protocol_types::document::DocumentError::conflict(
                    "未保存変更がある文書は再読み込みできません",
                ),
            ));
        }
        let path = resource
            .path
            .clone()
            .ok_or(BackendStateError::DocumentNotFound)?;
        let absolute = workspace.resolver.resolve_existing(&path)?;
        let data = workspace.files.read_file(&absolute)?;
        let resource = workspace
            .documents
            .get_mut(&document_id)
            .ok_or(BackendStateError::DocumentNotFound)?;
        resource.document.reload(data)?;
        let snapshot = resource.snapshot(&workspace.summary.workspace_id);
        let event = workspace.publish(EventBody::DocumentReplaced {
            document: snapshot.clone(),
        })?;
        Ok((
            ResponseBody::DocumentReload(DocumentHistoryResponse { document: snapshot }),
            vec![event],
        ))
    }

    pub(in crate::state) fn document_discard(
        &mut self,
        session: &BackendSession,
        request: protocol_wire::DocumentDiscardRequest,
    ) -> Result<(ResponseBody, Vec<PublishedEvent>), BackendStateError> {
        let workspace = self.workspace_mut(session)?;
        let workspace_id = workspace.summary.workspace_id.clone();
        let resource = workspace.require_attached_document_mut(session, &request.document_id)?;
        if resource
            .owner
            .as_ref()
            .is_some_and(|owner| owner != &session.session_id)
        {
            return Err(BackendStateError::DocumentNotOwner);
        }
        require_revision(
            &request.document_id,
            request.base_revision,
            resource.revision(),
        )?;
        resource.touch();
        let previous_path = resource.document.path().map(ToOwned::to_owned);
        let saved_path = resource
            .document
            .saved_fingerprint()
            .and(resource.path.clone());
        let saved = saved_path
            .map(|path| {
                let absolute = workspace.resolver.resolve_existing(&path).map_err(|_| {
                    ::protocol_types::document::DocumentError::conflict(
                        "保存済み内容を読み込めないため未保存変更を保持します",
                    )
                })?;
                workspace.files.read_file(&absolute).map_err(|_| {
                    ::protocol_types::document::DocumentError::conflict(
                        "保存済み内容を読み込めないため未保存変更を保持します",
                    )
                })
            })
            .transpose()?;
        let resource = workspace.require_attached_document_mut(session, &request.document_id)?;
        resource.document.discard(saved)?;
        if resource.document.path().is_none() {
            resource.path = None;
        }
        let snapshot = resource.snapshot(&workspace_id);
        if snapshot.path.is_none()
            && let Some(previous) = previous_path
        {
            workspace.documents.remove_path(&previous);
        }
        let event = workspace.publish(EventBody::DocumentReplaced {
            document: snapshot.clone(),
        })?;
        Ok((
            ResponseBody::DocumentDiscard(protocol_wire::DocumentDiscardResponse {
                document: snapshot,
            }),
            vec![event],
        ))
    }
    pub(in crate::state) fn document_save(
        &mut self,
        session: &BackendSession,
        document_id: DocumentId,
        base_revision: Revision,
    ) -> Result<(ResponseBody, Vec<PublishedEvent>), BackendStateError> {
        let workspace = self.workspace_mut(session)?;
        let files = workspace.files.clone();
        let relative = workspace
            .require_attached_document_mut(session, &document_id)?
            .path
            .clone()
            .ok_or(BackendStateError::DocumentNotFound)?;
        let path = workspace.resolver.resolve_new_file(&relative)?;
        let document = workspace.require_attached_document_mut(session, &document_id)?;
        require_revision(&document_id, base_revision, document.revision())?;
        let fingerprint = files.write_file(
            &path,
            &document.document.encoded_bytes(),
            document.document.saved_fingerprint(),
        )?;
        document.document.mark_saved(path, fingerprint);
        let revision = document.revision();
        let event = workspace.publish(EventBody::DocumentSaved {
            document_id: document_id.clone(),
            revision,
        })?;
        Ok((
            ResponseBody::DocumentSave(DocumentSaveResponse {
                document_id,
                revision,
            }),
            vec![event],
        ))
    }
}
