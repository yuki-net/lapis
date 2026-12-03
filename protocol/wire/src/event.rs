use serde::{Deserialize, Serialize};

use crate::{
    DocumentId, DocumentSnapshot, DocumentTransaction, ExtensionEventPayload, Revision,
    SnapshotReason, TerminalEvent, TerminalId, WorkspaceId,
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
        view: Option<protocol_types::workbench::WorkspaceView>,
    },
    #[serde(rename = "workspace.changed")]
    WorkspaceChanged { workspace_id: WorkspaceId },
    #[serde(rename = "files.changed")]
    FilesChanged { workspace_id: WorkspaceId },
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
    /// 内容は原則 capability で絞り込まない（サイズ上限のみ）。Git 拡張の event だけは
    /// `workspace.git.read` を持たない Session に内容を伏せる。
    #[serde(rename = "extension.event")]
    ExtensionEvent {
        workspace_id: WorkspaceId,
        extension_id: String,
        topic: String,
        payload: ExtensionEventPayload,
    },
    /// Terminal の画面差分など、量の多い出力。
    ///
    /// Desktop の QUIC では要求応答と分離したイベント用 stream へ流し、WebTransport は
    /// 単一 stream のため同じ stream へ流す。`is_high_frequency` で高頻度イベントを識別する。
    #[serde(rename = "terminal.output")]
    TerminalOutput {
        workspace_id: WorkspaceId,
        terminal_id: TerminalId,
        event: TerminalEvent,
    },
}

impl EventBody {
    /// 制御通信を詰まらせたくない高頻度イベントか。
    pub fn is_high_frequency(&self) -> bool {
        matches!(self, Self::TerminalOutput { .. })
    }

    /// event が明示する Workspace。Document 単位の event は Resource ID で解決するため `None`。
    ///
    /// Desktop の QUIC は応答（制御 stream）と event（イベント stream）の順序を保証しないため、
    /// Client は接続中の Workspace と照合してから連番へ反映する。
    pub fn workspace_id(&self) -> Option<&WorkspaceId> {
        match self {
            Self::WorkbenchChanged { workspace_id, .. }
            | Self::WorkspaceViewChanged { workspace_id, .. }
            | Self::WorkspaceChanged { workspace_id }
            | Self::FilesChanged { workspace_id }
            | Self::SnapshotRequired { workspace_id, .. }
            | Self::ExtensionEvent { workspace_id, .. }
            | Self::TerminalOutput { workspace_id, .. } => Some(workspace_id),
            Self::DocumentEdited { .. }
            | Self::DocumentSaved { .. }
            | Self::DocumentReplaced { .. }
            | Self::DocumentClosed { .. }
            | Self::DocumentOwner { .. } => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{EventEnvelope, EventSequence};

    fn extension_event(payload: serde_json::Value) -> EventBody {
        EventBody::ExtensionEvent {
            workspace_id: WorkspaceId::try_new("workspace-1").unwrap(),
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

    #[test]
    fn terminal_output_is_classified_as_high_frequency_and_round_trips() {
        use crate::{TerminalEvent, TerminalId, TerminalScreen, TerminalSize, TerminalStatus};
        use protocol_types::terminal::TerminalSnapshot;

        let terminal_id = TerminalId::new("terminal-1");
        let event = EventEnvelope {
            event_sequence: EventSequence::new(5),
            body: EventBody::TerminalOutput {
                workspace_id: WorkspaceId::try_new("workspace-1").unwrap(),
                terminal_id: terminal_id.clone(),
                event: TerminalEvent::Snapshot(TerminalSnapshot {
                    id: terminal_id,
                    cwd: std::path::PathBuf::from("."),
                    status: TerminalStatus::Running,
                    revision: 1,
                    screen: TerminalScreen::empty(TerminalSize::new(80, 24)),
                }),
            },
        };
        assert!(event.body.is_high_frequency());
        assert!(
            !EventBody::WorkspaceChanged {
                workspace_id: WorkspaceId::try_new("workspace-1").unwrap()
            }
            .is_high_frequency()
        );
        let json = serde_json::to_string(&event).unwrap();
        assert!(json.contains(r#""type":"terminal.output""#));
        assert_eq!(serde_json::from_str::<EventEnvelope>(&json).unwrap(), event);
    }
}
