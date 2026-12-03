use crate::BackendClient;
use crate::client::Client;
use ::protocol_types::document::{
    Document, DocumentCache, DocumentError, DocumentSubscription, Encoding, ExternalChange,
    Revision,
};
use protocol_types::editor_core::DocumentId;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    time::Duration,
};

mod connection;
mod relay;
#[cfg(test)]
mod tests;

use relay::forward_document_events;

/// Windowごとの購読へ変更通知を送る。満杯の購読は1件にまとめる。
#[derive(Default)]
struct DocumentChanges {
    senders: Mutex<Vec<mpsc::SyncSender<()>>>,
}

impl DocumentChanges {
    fn subscribe(&self) -> mpsc::Receiver<()> {
        let (sender, receiver) = mpsc::sync_channel(1);
        if let Ok(mut senders) = self.senders.lock() {
            senders.push(sender);
        }
        receiver
    }

    fn publish(&self) {
        let Ok(mut senders) = self.senders.lock() else {
            return;
        };
        senders.retain(|sender| {
            matches!(
                sender.try_send(()),
                Ok(()) | Err(mpsc::TrySendError::Full(()))
            )
        });
    }
}

struct HostDocumentSubscription {
    receiver: mpsc::Receiver<()>,
}

impl DocumentSubscription for HostDocumentSubscription {
    fn recv_timeout(&mut self, timeout: Duration) -> Result<bool, DocumentError> {
        match self.receiver.recv_timeout(timeout) {
            Ok(()) => Ok(true),
            Err(mpsc::RecvTimeoutError::Timeout) => Ok(false),
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                Err(DocumentError::io("Document購読が切断されました"))
            }
        }
    }
}

pub(super) struct HostDocuments {
    host: BackendClient,
    connections: Mutex<HashMap<protocol_wire::WorkspaceId, Client>>,
    resources: Mutex<HashMap<DocumentId, (Client, PathBuf)>>,
    changes: Arc<DocumentChanges>,
}

impl HostDocuments {
    pub(super) fn new(host: BackendClient) -> Self {
        Self {
            host,
            connections: Mutex::new(HashMap::new()),
            resources: Mutex::new(HashMap::new()),
            changes: Arc::new(DocumentChanges::default()),
        }
    }

    fn connection(&self, workspace: protocol_wire::WorkspaceId) -> Result<Client, DocumentError> {
        let mut connections = self
            .connections
            .lock()
            .map_err(|_| DocumentError::io("Document接続を取得できません"))?;
        if let Some(client) = connections.get(&workspace) {
            return Ok(client.clone());
        }
        let client = self
            .host
            .connect_workspace(workspace.clone())
            .map_err(|error| DocumentError::io(error.to_string()))?;
        connections.insert(workspace, client.clone());
        forward_document_events(client.clone(), Arc::downgrade(&self.changes));
        Ok(client)
    }
    fn connect(&self, root: &Path) -> Result<Client, DocumentError> {
        let workspace = self
            .host
            .register_workspace(root)
            .map_err(|error| DocumentError::io(error.to_string()))?;
        self.connection(workspace)
    }

    fn request(
        client: &Client,
        body: protocol_wire::RequestBody,
    ) -> Result<protocol_wire::ResponseBody, DocumentError> {
        match client
            .request(body)
            .map_err(|error| DocumentError::io(error.to_string()))?
        {
            protocol_wire::ResponseBody::Error(error) => {
                if error.code.as_str() == protocol_wire::REVISION_CONFLICT
                    || error.revision_conflict.is_some()
                {
                    Err(DocumentError::conflict(error.code.as_str()))
                } else if error.code.as_str() == "document_conflict" {
                    Err(DocumentError::conflict(
                        "Document が外部変更と競合しています",
                    ))
                } else {
                    Err(DocumentError::io(error.code.as_str()))
                }
            }
            response => Ok(response),
        }
    }

    fn resource(
        &self,
        id: &DocumentId,
    ) -> Result<(Client, PathBuf, protocol_wire::DocumentId), DocumentError> {
        let (client, root) = self
            .resources
            .lock()
            .map_err(|_| DocumentError::io("Document 接続 lock に失敗しました"))?
            .get(id)
            .cloned()
            .ok_or_else(|| DocumentError::io("Document 接続がありません"))?;
        let id = protocol_wire::DocumentId::try_new(id.as_str())
            .map_err(|_| DocumentError::io("Document ID が不正です"))?;
        Ok((client, root, id))
    }

    fn cache(
        &self,
        client: Client,
        root: PathBuf,
        snapshot: protocol_wire::DocumentSnapshot,
    ) -> Result<DocumentCache, DocumentError> {
        let id = DocumentId::new(snapshot.document_id.as_str());
        let owner = snapshot
            .owner
            .as_ref()
            .map(|owner| protocol_types::editor_core::SessionId::new(owner.as_str()));
        let is_owner = owner.as_ref().is_some_and(|owner| {
            client
                .session_id()
                .is_some_and(|session| session.as_str() == owner.as_str())
        });
        let path = snapshot.path.map(|path| root.join(path.as_str()));
        let document = Document::from_snapshot(
            path,
            snapshot.content,
            match snapshot.encoding {
                protocol_wire::DocumentEncoding::Utf8 => Encoding::Utf8,
                protocol_wire::DocumentEncoding::Utf8Bom => Encoding::Utf8Bom,
                protocol_wire::DocumentEncoding::Utf16Le => Encoding::Utf16Le,
                protocol_wire::DocumentEncoding::Utf16Be => Encoding::Utf16Be,
            },
            Revision::new(snapshot.revision.number()),
            snapshot.dirty,
        );
        self.resources
            .lock()
            .map_err(|_| DocumentError::io("Document 接続 lock に失敗しました"))?
            .insert(id.clone(), (client, root));
        Ok(DocumentCache {
            reused: true,
            id,
            document,
            can_undo: snapshot.can_undo,
            can_redo: snapshot.can_redo,
            external_change: match snapshot.external_change {
                protocol_wire::DocumentExternalChange::Unchanged => ExternalChange::Unchanged,
                protocol_wire::DocumentExternalChange::Modified => ExternalChange::Modified,
                protocol_wire::DocumentExternalChange::Deleted => ExternalChange::Deleted,
            },
            owner,
            is_owner,
        })
    }

    fn inspect(&self, id: &DocumentId) -> Result<DocumentCache, DocumentError> {
        let (client, root, document_id) = self.resource(id)?;
        let response = Self::request(
            &client,
            protocol_wire::RequestBody::DocumentInspect(protocol_wire::DocumentInspectRequest {
                document_id,
            }),
        )?;
        let protocol_wire::ResponseBody::DocumentInspect(response) = response else {
            return Err(DocumentError::io("Document 応答が不正です"));
        };
        self.cache(client, root, response.document)
    }
}
