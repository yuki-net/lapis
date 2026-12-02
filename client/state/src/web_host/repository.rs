//! Workspace・設定・Git・検索のうち Web が提供しない操作の実装。

use std::path::{Path, PathBuf};

use types::editor_core::WorkspaceId;
use types::settings::{SettingsDocument, SettingsError, SettingsRepository, SettingsScope};
use types::workspace::{
    FileEntry, SearchError, SearchHit, WorkspaceError, WorkspaceIdentity, WorkspaceRepository,
    WorkspaceSearchBackend,
};

use super::ROOT;
use super::backend::WebBackend;
use crate::{WorkspaceDialog, WorkspaceStateRepository, WorkspaceViewState};

const UNAVAILABLE: &str = "Webではこの機能に接続していません";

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
        Err(SearchError::new(UNAVAILABLE))
    }
}
