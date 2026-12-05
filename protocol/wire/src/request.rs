use serde::{Deserialize, Serialize};

use crate::{
    DocumentCloseRequest, DocumentCreateRequest, DocumentEditRequest, DocumentHistoryRequest,
    DocumentOpenRequest, DocumentSaveRequest, FileTreeRequest, SnapshotRequest,
    WorkspaceCloseRequest, WorkspaceConnectRequest, WorkspaceId, WorkspaceListRequest,
    WorkspaceSearchRequest, capability,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload")]
/// Client から Host への要求。tag は method 名。
pub enum RequestBody {
    #[serde(rename = "workbench.get")]
    WorkbenchGet(crate::WorkbenchGetRequest),
    #[serde(rename = "workbench.put")]
    WorkbenchPut(crate::WorkbenchPutRequest),
    #[serde(rename = "host.worktree_path")]
    HostWorktree(protocol_types::editor_core::TaskId),
    #[serde(rename = "host.register_workspace")]
    HostRegister(crate::HostRegisterRequest),
    #[serde(rename = "host.invite")]
    HostInvite(crate::HostInviteRequest),
    #[serde(rename = "host.addresses.list")]
    HostAddressList(crate::HostAddressListRequest),
    #[serde(rename = "host.devices.list")]
    HostDeviceList(crate::HostDeviceListRequest),
    #[serde(rename = "host.devices.revoke")]
    HostDeviceRevoke(crate::HostDeviceRevokeRequest),
    #[serde(rename = "host.extensions.list")]
    HostExtensions(crate::HostExtensionsListRequest),
    #[serde(rename = "host.extensions.set_enabled")]
    HostExtensionSetEnabled(crate::HostExtensionSetEnabledRequest),
    #[serde(rename = "host.extensions.capabilities")]
    HostExtensionCapabilities(crate::HostExtensionCapabilitiesRequest),
    #[serde(rename = "host.extensions.set_capability")]
    HostExtensionSetCapability(crate::HostExtensionSetCapabilityRequest),
    #[serde(rename = "host.extensions.dispatch")]
    HostExtensionDispatch(crate::HostExtensionDispatchRequest),
    #[serde(rename = "host.extensions.event")]
    HostExtensionEvent(crate::HostExtensionEventRequest),
    #[serde(rename = "terminal")]
    Terminal(crate::TerminalRequest),
    #[serde(rename = "document.relocate")]
    DocumentRelocate(crate::DocumentRelocateRequest),
    #[serde(rename = "files.create_directory")]
    CreateDirectory(crate::CreateDirectoryRequest),
    #[serde(rename = "document.inspect")]
    DocumentInspect(crate::DocumentInspectRequest),
    #[serde(rename = "document.untitled")]
    DocumentUntitled(crate::DocumentUntitledRequest),
    #[serde(rename = "document.save_as")]
    DocumentSaveAs(crate::DocumentSaveAsRequest),
    #[serde(rename = "document.reload")]
    DocumentReload(DocumentHistoryRequest),
    #[serde(rename = "document.discard")]
    DocumentDiscard(crate::DocumentDiscardRequest),
    #[serde(rename = "workspace.execute")]
    WorkspaceExecute(crate::WorkspaceOperationRequest),
    #[serde(rename = "workspace.list")]
    WorkspaceList(WorkspaceListRequest),
    #[serde(rename = "workspace.connect")]
    WorkspaceConnect(WorkspaceConnectRequest),
    #[serde(rename = "workspace.close")]
    WorkspaceClose(WorkspaceCloseRequest),
    #[serde(rename = "workspace.view.subscribe")]
    WorkspaceViewSubscribe(crate::WorkspaceViewSubscribeRequest),
    #[serde(rename = "workspace.view.unsubscribe")]
    WorkspaceViewUnsubscribe(crate::WorkspaceViewUnsubscribeRequest),
    #[serde(rename = "workspace.view.update")]
    WorkspaceViewUpdate(crate::WorkspaceViewUpdateRequest),
    #[serde(rename = "files.tree")]
    FileTree(FileTreeRequest),
    #[serde(rename = "workspace.search")]
    WorkspaceSearch(WorkspaceSearchRequest),
    #[serde(rename = "document.open")]
    DocumentOpen(DocumentOpenRequest),
    #[serde(rename = "document.create")]
    DocumentCreate(DocumentCreateRequest),
    #[serde(rename = "document.edit")]
    DocumentEdit(DocumentEditRequest),
    #[serde(rename = "document.save")]
    DocumentSave(DocumentSaveRequest),
    #[serde(rename = "document.undo")]
    DocumentUndo(DocumentHistoryRequest),
    #[serde(rename = "document.redo")]
    DocumentRedo(DocumentHistoryRequest),
    #[serde(rename = "document.close")]
    DocumentClose(DocumentCloseRequest),
    #[serde(rename = "document.claim")]
    DocumentClaim(crate::DocumentClaimRequest),
    #[serde(rename = "document.release")]
    DocumentRelease(crate::DocumentReleaseRequest),
    #[serde(rename = "snapshot.resync")]
    SnapshotResync(SnapshotRequest),
}

impl RequestBody {
    pub const fn method(&self) -> &'static str {
        match self {
            Self::WorkbenchGet(_) => "workbench.get",
            Self::WorkbenchPut(_) => "workbench.put",
            Self::HostWorktree(_) => "host.worktree_path",
            Self::HostRegister(_) => "host.register_workspace",
            Self::HostInvite(_) => "host.invite",
            Self::HostAddressList(_) => "host.addresses.list",
            Self::HostDeviceList(_) => "host.devices.list",
            Self::HostDeviceRevoke(_) => "host.devices.revoke",
            Self::HostExtensions(_) => "host.extensions.list",
            Self::HostExtensionSetEnabled(_) => "host.extensions.set_enabled",
            Self::HostExtensionCapabilities(_) => "host.extensions.capabilities",
            Self::HostExtensionSetCapability(_) => "host.extensions.set_capability",
            Self::HostExtensionDispatch(_) => "host.extensions.dispatch",
            Self::HostExtensionEvent(_) => "host.extensions.event",
            Self::Terminal(_) => "terminal",
            Self::DocumentRelocate(_) => "document.relocate",
            Self::CreateDirectory(_) => "files.create_directory",
            Self::DocumentInspect(_) => "document.inspect",
            Self::DocumentUntitled(_) => "document.untitled",
            Self::DocumentSaveAs(_) => "document.save_as",
            Self::DocumentReload(_) => "document.reload",
            Self::DocumentDiscard(_) => "document.discard",
            Self::WorkspaceExecute(_) => "workspace.execute",
            Self::WorkspaceList(_) => "workspace.list",
            Self::WorkspaceConnect(_) => "workspace.connect",
            Self::WorkspaceClose(_) => "workspace.close",
            Self::WorkspaceViewSubscribe(_) => "workspace.view.subscribe",
            Self::WorkspaceViewUnsubscribe(_) => "workspace.view.unsubscribe",
            Self::WorkspaceViewUpdate(_) => "workspace.view.update",
            Self::FileTree(_) => "files.tree",
            Self::WorkspaceSearch(_) => "workspace.search",
            Self::DocumentOpen(_) => "document.open",
            Self::DocumentCreate(_) => "document.create",
            Self::DocumentEdit(_) => "document.edit",
            Self::DocumentSave(_) => "document.save",
            Self::DocumentUndo(_) => "document.undo",
            Self::DocumentRedo(_) => "document.redo",
            Self::DocumentClose(_) => "document.close",
            Self::DocumentClaim(_) => "document.claim",
            Self::DocumentRelease(_) => "document.release",
            Self::SnapshotResync(_) => "snapshot.resync",
        }
    }

    pub const fn required_capability(&self) -> &'static str {
        match self {
            Self::WorkbenchGet(_) => capability::WORKSPACE_SYNC,
            Self::WorkbenchPut(_) => capability::WORKBENCH_WRITE,
            Self::HostRegister(_) => capability::WORKSPACES_REGISTER,
            Self::HostWorktree(_)
            | Self::HostInvite(_)
            | Self::HostAddressList(_)
            | Self::DocumentRelocate(_) => capability::HOST_MANAGE,
            Self::HostDeviceList(_) | Self::HostDeviceRevoke(_) => capability::HOST_MANAGE,
            Self::HostExtensionDispatch(_) | Self::HostExtensionEvent(_) => {
                capability::EXTENSIONS_EXECUTE
            }
            Self::Terminal(_) => capability::WORKSPACE_TERMINAL,
            Self::HostExtensionSetEnabled(_) | Self::HostExtensionSetCapability(_) => {
                capability::EXTENSIONS_MANAGE
            }
            Self::HostExtensions(_) | Self::HostExtensionCapabilities(_) => {
                capability::EXTENSIONS_READ
            }
            Self::CreateDirectory(_) => capability::FILES_WRITE,
            Self::DocumentInspect(_) => capability::DOCUMENTS_READ,
            Self::DocumentUntitled(_)
            | Self::DocumentSaveAs(_)
            | Self::DocumentReload(_)
            | Self::DocumentDiscard(_) => capability::DOCUMENTS_WRITE,
            Self::WorkspaceExecute(request) => request.operation.required_capability(),
            Self::WorkspaceList(_) => capability::WORKSPACES,
            Self::WorkspaceConnect(_) | Self::WorkspaceClose(_) => capability::WORKSPACES_CONNECT,
            Self::WorkspaceViewSubscribe(_) | Self::WorkspaceViewUnsubscribe(_) => {
                capability::WORKSPACE_SYNC
            }
            Self::WorkspaceViewUpdate(_) => capability::WORKBENCH_WRITE,
            Self::FileTree(_) | Self::WorkspaceSearch(_) => capability::FILES_READ,
            Self::DocumentOpen(_) | Self::DocumentClose(_) => capability::DOCUMENTS_READ,
            Self::DocumentCreate(_)
            | Self::DocumentEdit(_)
            | Self::DocumentSave(_)
            | Self::DocumentUndo(_)
            | Self::DocumentRedo(_)
            | Self::DocumentClaim(_)
            | Self::DocumentRelease(_) => capability::DOCUMENTS_WRITE,
            Self::SnapshotResync(_) => capability::WORKSPACE_SYNC,
        }
    }

    /// Request自身が明示するWorkspace。Resource ID経由のRequestはbackend所有権表で解決する。
    pub const fn workspace_id(&self) -> Option<&WorkspaceId> {
        match self {
            Self::WorkbenchGet(request) => Some(&request.workspace_id),
            Self::WorkbenchPut(request) => Some(&request.workspace_id),
            Self::HostRegister(_)
            | Self::HostWorktree(_)
            | Self::HostInvite(_)
            | Self::HostAddressList(_)
            | Self::HostDeviceList(_)
            | Self::HostDeviceRevoke(_)
            | Self::HostExtensions(_)
            | Self::HostExtensionSetEnabled(_)
            | Self::HostExtensionCapabilities(_)
            | Self::HostExtensionSetCapability(_)
            | Self::HostExtensionDispatch(_)
            | Self::DocumentRelocate(_) => None,
            Self::HostExtensionEvent(request) => Some(&request.workspace_id),
            Self::Terminal(request) => Some(request.workspace_id()),
            Self::CreateDirectory(request) => Some(&request.workspace_id),
            Self::DocumentUntitled(request) => Some(&request.workspace_id),
            Self::DocumentInspect(_)
            | Self::DocumentSaveAs(_)
            | Self::DocumentReload(_)
            | Self::DocumentDiscard(_) => None,
            Self::WorkspaceExecute(request) => Some(&request.workspace_id),
            Self::WorkspaceList(_) => None,
            Self::WorkspaceConnect(request) => Some(&request.workspace_id),
            Self::WorkspaceClose(request) => Some(&request.workspace_id),
            Self::WorkspaceViewSubscribe(request) => Some(&request.workspace_id),
            Self::WorkspaceViewUnsubscribe(request) => Some(&request.workspace_id),
            Self::WorkspaceViewUpdate(request) => Some(&request.workspace_id),
            Self::FileTree(request) => Some(&request.workspace_id),
            Self::WorkspaceSearch(request) => Some(&request.workspace_id),
            Self::DocumentOpen(request) => Some(&request.workspace_id),
            Self::DocumentCreate(request) => Some(&request.workspace_id),
            Self::SnapshotResync(request) => Some(&request.workspace_id),
            Self::DocumentEdit(_)
            | Self::DocumentSave(_)
            | Self::DocumentUndo(_)
            | Self::DocumentRedo(_)
            | Self::DocumentClose(_)
            | Self::DocumentClaim(_)
            | Self::DocumentRelease(_) => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::WorkspaceId;

    #[test]
    fn workbench_write_requires_its_own_capability_and_workspace() {
        let workspace_id = WorkspaceId::try_new("workspace-1").unwrap();
        let read = RequestBody::WorkbenchGet(crate::WorkbenchGetRequest {
            workspace_id: workspace_id.clone(),
        });
        let write = RequestBody::WorkbenchPut(crate::WorkbenchPutRequest {
            workspace_id: workspace_id.clone(),
            expected_revision: 0,
            view: serde_json::json!({}),
        });
        assert_eq!(read.required_capability(), capability::WORKSPACE_SYNC);
        assert_eq!(write.required_capability(), capability::WORKBENCH_WRITE);
        assert_eq!(write.workspace_id(), Some(&workspace_id));
    }

    #[test]
    fn document_discard_is_revision_checked_write_operation() {
        let request = RequestBody::DocumentDiscard(crate::DocumentDiscardRequest {
            document_id: crate::DocumentId::try_new("document-1").unwrap(),
            base_revision: crate::Revision::new(12),
        });
        assert_eq!(request.method(), "document.discard");
        assert_eq!(request.required_capability(), capability::DOCUMENTS_WRITE);
        assert_eq!(request.workspace_id(), None);
        let encoded = serde_json::to_string(&request).unwrap();
        assert_eq!(
            serde_json::from_str::<RequestBody>(&encoded).unwrap(),
            request
        );
        assert!(encoded.contains("\"base_revision\":12"));
    }

    #[test]
    fn legacy_terminal_request_is_rejected() {
        let value = serde_json::json!({"type": "terminal.start", "payload": {}});
        assert!(serde_json::from_value::<RequestBody>(value).is_err());
    }

    #[test]
    fn terminal_requests_are_scoped_to_their_workspace_and_capability() {
        let workspace_id = WorkspaceId::try_new("workspace-1").unwrap();
        let request = RequestBody::Terminal(crate::TerminalRequest::List {
            workspace_id: workspace_id.clone(),
            cwd: Some(crate::WorkspaceRelativePath::parse("crates/app").unwrap()),
        });
        assert_eq!(request.method(), "terminal");
        assert_eq!(
            request.required_capability(),
            capability::WORKSPACE_TERMINAL
        );
        assert_eq!(request.workspace_id(), Some(&workspace_id));
        let encoded = serde_json::to_string(&request).unwrap();
        assert_eq!(
            serde_json::from_str::<RequestBody>(&encoded).unwrap(),
            request
        );
    }

    #[test]
    fn view_state_sharing_separates_subscription_from_updates() {
        let workspace_id = WorkspaceId::try_new("workspace-1").unwrap();
        let subscribe = RequestBody::WorkspaceViewSubscribe(crate::WorkspaceViewSubscribeRequest {
            workspace_id: workspace_id.clone(),
        });
        let unsubscribe =
            RequestBody::WorkspaceViewUnsubscribe(crate::WorkspaceViewUnsubscribeRequest {
                workspace_id: workspace_id.clone(),
            });
        let update = RequestBody::WorkspaceViewUpdate(crate::WorkspaceViewUpdateRequest {
            workspace_id: workspace_id.clone(),
            view: crate::WorkspaceView {
                open_documents: Vec::new(),
                active_path: None,
                active_document_id: None,
            },
        });

        assert_eq!(subscribe.method(), "workspace.view.subscribe");
        assert_eq!(unsubscribe.method(), "workspace.view.unsubscribe");
        assert_eq!(update.method(), "workspace.view.update");
        assert_eq!(subscribe.required_capability(), capability::WORKSPACE_SYNC);
        assert_eq!(
            unsubscribe.required_capability(),
            capability::WORKSPACE_SYNC
        );
        assert_eq!(update.required_capability(), capability::WORKBENCH_WRITE);
        assert_eq!(update.workspace_id(), Some(&workspace_id));
    }

    #[test]
    fn workspace_search_requires_file_read_and_names_its_workspace() {
        let workspace_id = WorkspaceId::try_new("workspace-1").unwrap();
        let request = RequestBody::WorkspaceSearch(crate::WorkspaceSearchRequest {
            workspace_id: workspace_id.clone(),
            query: "needle".to_owned(),
        });

        assert_eq!(request.method(), "workspace.search");
        assert_eq!(request.required_capability(), capability::FILES_READ);
        assert_eq!(request.workspace_id(), Some(&workspace_id));
        let encoded = serde_json::to_string(&request).unwrap();
        assert!(encoded.contains(r#""type":"workspace.search""#));
        assert_eq!(
            serde_json::from_str::<RequestBody>(&encoded).unwrap(),
            request
        );
    }

    #[test]
    fn direct_workspace_is_exposed_before_resource_dispatch() {
        let workspace_id = WorkspaceId::try_new("workspace-1").unwrap();
        let tree = RequestBody::FileTree(crate::FileTreeRequest {
            workspace_id: workspace_id.clone(),
            path: None,
        });
        assert_eq!(tree.workspace_id(), Some(&workspace_id));
    }
}
