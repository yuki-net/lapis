//! Workspace・設定・検索のうち Web が提供しない操作の実装。

use std::path::{Path, PathBuf};

use protocol_types::settings::{
    SettingsDocument, SettingsError, SettingsRepository, SettingsScope,
};
use protocol_types::workspace::{
    FileEntry, SearchError, SearchHit, WorkspaceError, WorkspaceIdentity, WorkspaceRepository,
    WorkspaceSearchBackend,
};

use super::ROOT;
use super::backend::WebBackend;
use crate::{WorkspaceDialog, WorkspaceStateRepository, WorkspaceViewState};

impl WorkspaceRepository for WebBackend {
    fn identity(&self, _: &Path) -> Result<Option<WorkspaceIdentity>, WorkspaceError> {
        self.with(|state| Some(state.workspace_identity.clone()))
            .map_err(WorkspaceError::new)
    }

    fn create_directory(&self, _: &Path, _: &str) -> Result<(), WorkspaceError> {
        Err(WorkspaceError::new("Webからはフォルダーを作成できません"))
    }

    fn list_tree(&self, _: &Path) -> Result<Vec<FileEntry>, WorkspaceError> {
        self.with(|state| state.replica.borrow().entries.clone())
            .map_err(WorkspaceError::new)
    }
}

impl WorkspaceDialog for WebBackend {
    fn choose_workspace_path(&self) -> Option<PathBuf> {
        Some(ROOT.into())
    }
    fn choose_file_path(&self) -> Option<PathBuf> {
        None
    }
    fn choose_save_path(&self, suggested_name: &str) -> Option<PathBuf> {
        Some(Path::new(ROOT).join(suggested_name))
    }
}

impl WorkspaceStateRepository for WebBackend {
    fn load(&self) -> Result<Option<WorkspaceViewState>, WorkspaceError> {
        Ok(None)
    }
    fn save(&self, _: &WorkspaceViewState) -> Result<(), WorkspaceError> {
        Ok(())
    }
}

impl SettingsRepository for WebBackend {
    fn load(&self) -> Result<SettingsDocument, SettingsError> {
        // Web はこのブラウザーセッションだけの設定を持つ。保存先はまだ無い。
        Ok(SettingsDocument::empty(SettingsScope::User))
    }
    fn save(&self, _: &SettingsDocument) -> Result<(), SettingsError> {
        Ok(())
    }
}

impl WorkspaceSearchBackend for WebBackend {
    fn search(
        &self,
        _: &Path,
        _: &str,
        _: &std::sync::atomic::AtomicBool,
    ) -> Result<Vec<SearchHit>, SearchError> {
        // ブラウザーは同期で Host の応答を待てない。UI は start_search を使う。
        Err(SearchError::unsupported(
            "Web の検索は Host の応答を非同期に待って実行します",
        ))
    }

    fn start_search(
        self: std::sync::Arc<Self>,
        _root: PathBuf,
        query: String,
        cancelled: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Option<std::sync::mpsc::Receiver<Result<Vec<SearchHit>, SearchError>>> {
        let (sender, receiver) = std::sync::mpsc::channel();
        wasm_bindgen_futures::spawn_local(async move {
            let _ = sender.send(super::search::search(&query, &cancelled).await);
        });
        Some(receiver)
    }
}
