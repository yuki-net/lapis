use serde::{Deserialize, Serialize};

use crate::{
    DocumentId, DocumentSnapshot, DocumentTransaction, ExtensionEventPayload, Revision,
    SnapshotReason, WorkspaceId,
};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", content = "payload")]
/// Host から Client へ送る状態変化。
pub enum EventBody {
    #[serde(rename = "workbench.changed")]
    WorkbenchChanged {
        workspace_id: WorkspaceId,
        revision: u64,
    },
    /// 購読中の view state の置き換え。差分ではなく、最後に受理した値そのもの。
    ///
    /// 読取り権限を持たない Session へは、連番を保つために `view` を `None` にした
    /// 内容なしの通知だけを配る。受け取った Client は `None` を適用しない。
    #[serde(rename = "workspace.view_changed")]
    WorkspaceViewChanged {
        workspace_id: WorkspaceId,
        revision: u64,
        view: Option<workbench::WorkspaceView>,
    },
    #[serde(rename = "workspace.changed")]
    WorkspaceChanged { workspace_id: WorkspaceId },
    #[serde(rename = "files.changed")]
    FilesChanged { workspace_id: WorkspaceId },
    #[serde(rename = "git.status_changed")]
    GitStatusChanged {
        workspace_id: WorkspaceId,
        repository: crate::git::GitRepositoryStatus,
    },
    #[serde(rename = "git.repositories_changed")]
    GitRepositoriesChanged { workspace_id: WorkspaceId },
    #[serde(rename = "git.worktrees_changed")]
    GitWorktreesChanged { workspace_id: WorkspaceId },
    #[serde(rename = "document.edited")]
    DocumentEdited {
        document_id: DocumentId,
        base_revision: Revision,
        revision: Revision,
        transaction: DocumentTransaction,
    },
    #[serde(rename = "document.saved")]
    DocumentSaved {
        document_id: DocumentId,
        revision: Revision,
    },
    #[serde(rename = "document.replaced")]
    DocumentReplaced { document: DocumentSnapshot },
    #[serde(rename = "document.closed")]
    DocumentClosed { document_id: DocumentId },
    #[serde(rename = "document.owner")]
    DocumentOwner {
        document_id: DocumentId,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        owner: Option<crate::SessionId>,
    },
    #[serde(rename = "snapshot.required")]
    SnapshotRequired {
        workspace_id: WorkspaceId,
        reason: SnapshotReason,
    },
    /// 拡張が発行した汎用イベント。
    ///
    /// payload は不透明な JSON で、Workspace を購読する全 Session へそのまま配信する。
    /// capability による内容の絞り込みは行わない（サイズ上限のみ）。
    #[serde(rename = "extension.event")]
    ExtensionEvent {
        extension_id: String,
        topic: String,
        payload: ExtensionEventPayload,
    },
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EventEnvelope, EventSequence};

    fn extension_event(payload: serde_json::Value) -> EventBody {
        EventBody::ExtensionEvent {
            extension_id: "dev.example.git".to_owned(),
            topic: "status.changed".to_owned(),
            payload: ExtensionEventPayload::try_new(payload).unwrap(),
        }
    }

    #[test]
    fn extension_event_round_trips_through_the_event_envelope() {
        let event = EventEnvelope {
            event_sequence: EventSequence::new(9),
            body: extension_event(serde_json::json!({"branch": "main"})),
        };

        let json = serde_json::to_string(&event).unwrap();
        assert!(json.contains(r#""type":"extension.event""#));
        assert_eq!(serde_json::from_str::<EventEnvelope>(&json).unwrap(), event);
    }

    #[test]
    fn extension_event_payload_is_size_bounded_on_deserialization() {
        let oversized =
            serde_json::json!({"blob": "x".repeat(crate::MAX_EXTENSION_EVENT_PAYLOAD_BYTES)});
        let payload = ExtensionEventPayload::try_new(oversized.clone());
        assert!(payload.is_err(), "上限超過は構築時に拒否する");
        let wire = serde_json::json!({
            "event_sequence": 1,
            "type": "extension.event",
            "payload": {
                "extension_id": "dev.example.git",
                "topic": "status.changed",
                "payload": oversized,
            }
        });
        assert!(
            serde_json::from_value::<EventEnvelope>(wire).is_err(),
            "上限超過は wire の deserialization でも拒否する"
        );
        let within = serde_json::json!({"blob": "x".repeat(1024)});
        assert!(ExtensionEventPayload::try_new(within).is_ok());
    }
}
