use std::{fs, path::PathBuf};

use ::protocol_types::workspace::WorkspaceError;
use client_state::{
    ConversationRecord, ConversationRepository, ConversationState, Project, ZoneLayoutViewState,
};
use protocol_types::editor_core::ConversationId;
use serde::{Deserialize, Serialize};

use crate::storage::{atomic_json_write, user_data_directory};

#[derive(Clone)]
pub struct LocalConversationRepository {
    pub(crate) path: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct StoredConversations {
    version: u32,
    #[serde(default)]
    projects: Vec<Project>,
    records: Vec<ConversationRecord>,
    active: ConversationId,
}

fn decode_conversations(bytes: &[u8]) -> Result<StoredConversations, serde_json::Error> {
    let mut value: serde_json::Value = serde_json::from_slice(bytes)?;
    if let Some(records) = value
        .get_mut("records")
        .and_then(serde_json::Value::as_array_mut)
    {
        for record in records {
            let Some(view) = record
                .get_mut("view")
                .and_then(serde_json::Value::as_object_mut)
            else {
                continue;
            };
            discard_invalid_layout(view);
        }
    }
    serde_json::from_value(value)
}

fn discard_invalid_layout(view: &mut serde_json::Map<String, serde_json::Value>) {
    if let Some(layout) = view.get("layout")
        && !layout.is_null()
        && !serde_json::from_value::<ZoneLayoutViewState>(layout.clone())
            .is_ok_and(|layout| layout.version == client_state::ZONE_LAYOUT_VERSION)
    {
        view.remove("layout");
    }
}

impl LocalConversationRepository {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn user_default() -> Self {
        Self::new(user_data_directory().join("conversations-v1.json"))
    }
}

impl ConversationRepository for LocalConversationRepository {
    fn load(&self) -> Result<ConversationState, WorkspaceError> {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Default::default());
            }
            Err(error) => return Err(WorkspaceError::new(error.to_string())),
        };
        let stored =
            decode_conversations(&bytes).map_err(|error| WorkspaceError::new(error.to_string()))?;
        if stored.version != 1 {
            return Err(WorkspaceError::new("未対応の Conversation 復元形式です"));
        }
        Ok((stored.projects, stored.records, Some(stored.active)))
    }

    fn save(
        &self,
        expected: &ConversationState,
        projects: &[Project],
        records: &[ConversationRecord],
        active: &ConversationId,
    ) -> Result<(), WorkspaceError> {
        if let Some(parent) = self.path.parent() {
            fs::create_dir_all(parent).map_err(|error| WorkspaceError::new(error.to_string()))?;
        }
        let mut lock_path = self.path.as_os_str().to_owned();
        lock_path.push(".lock");
        let lock = fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(lock_path)
            .map_err(|error| WorkspaceError::new(error.to_string()))?;
        lock.lock()
            .map_err(|error| WorkspaceError::new(error.to_string()))?;
        if &self.load()? != expected {
            return Err(WorkspaceError::new(
                "別のWindowがProject/Conversationを更新しました。下書きを保持したまま、Windowを開き直してください",
            ));
        }
        atomic_json_write(
            &self.path,
            &StoredConversations {
                version: 1,
                projects: projects.to_vec(),
                records: records.to_vec(),
                active: active.clone(),
            },
        )
    }
}
