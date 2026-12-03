use std::{
    fs,
    path::{Path, PathBuf},
};

use protocol_types::settings::{
    DOCUMENT_VERSION, LEGACY_DOCUMENT_VERSION, LegacyGlobalSettings, SettingsDocument,
    SettingsError, SettingsRepository, SettingsScope,
};

use crate::storage::{atomic_json_write, user_data_directory};

#[derive(Clone)]
pub struct LocalUserSettingsRepository {
    path: PathBuf,
    /// 旧形式の保存先。存在すれば読み替えの入力にする。
    legacy_path: Option<PathBuf>,
}

impl LocalUserSettingsRepository {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            legacy_path: None,
        }
    }

    pub fn with_legacy(path: PathBuf, legacy_path: PathBuf) -> Self {
        Self {
            path,
            legacy_path: Some(legacy_path),
        }
    }

    /// 状態ディレクトリからユーザー設定の保存先を組み立てる。
    pub fn in_directory(directory: &Path) -> Self {
        Self::with_legacy(
            directory.join("settings.json"),
            directory.join("settings-v1.json"),
        )
    }

    pub fn user_default() -> Self {
        Self::in_directory(&user_data_directory())
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// version を見て、現在形式か旧形式かを振り分ける。
    fn decode(&self, bytes: &[u8]) -> Result<SettingsDocument, SettingsError> {
        let version = serde_json::from_slice::<serde_json::Value>(bytes)
            .map_err(|error| SettingsError::new(error.to_string()))?
            .get("version")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(u64::from(LEGACY_DOCUMENT_VERSION));
        let document = match u32::try_from(version).ok() {
            Some(DOCUMENT_VERSION) => serde_json::from_slice::<SettingsDocument>(bytes)
                .map_err(|error| SettingsError::new(error.to_string()))?,
            Some(LEGACY_DOCUMENT_VERSION) => {
                let legacy: LegacyGlobalSettings = serde_json::from_slice(bytes)
                    .map_err(|error| SettingsError::new(error.to_string()))?;
                SettingsDocument::from_legacy(legacy)
            }
            _ => {
                return Err(SettingsError::new(format!(
                    "未対応の設定ファイルversionです: {version}"
                )));
            }
        };
        if document.scope() != &SettingsScope::User {
            return Err(SettingsError::new(
                "ユーザー設定ファイルのスコープが一致しません",
            ));
        }
        Ok(document)
    }
}

impl SettingsRepository for LocalUserSettingsRepository {
    fn load(&self) -> Result<SettingsDocument, SettingsError> {
        let read = |path: &Path| -> Result<Option<Vec<u8>>, SettingsError> {
            match fs::read(path) {
                Ok(bytes) => Ok(Some(bytes)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(SettingsError::new(error.to_string())),
            }
        };
        // 現在形式を優先し、無ければ旧形式から移行する。
        let bytes = match read(&self.path)? {
            Some(bytes) => Some(bytes),
            None => match &self.legacy_path {
                Some(path) => read(path)?,
                None => None,
            },
        };
        match bytes {
            Some(bytes) => self.decode(&bytes),
            None => Ok(SettingsDocument::empty(SettingsScope::User)),
        }
    }

    fn save(&self, document: &SettingsDocument) -> Result<(), SettingsError> {
        atomic_json_write(&self.path, document)
            .map_err(|error| SettingsError::new(error.to_string()))
    }
}
