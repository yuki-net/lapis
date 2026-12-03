use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

use client_state::{DeclarationCacheRecord, DeclarationCacheRepository};

/// 宣言キャッシュのファイル実装。壊れた file は捨てずにエラーを返し、
/// 呼び出し側が「宣言なし・配置なし」で起動できるようにする。
pub struct LocalDeclarationCacheRepository {
    path: PathBuf,
}

impl LocalDeclarationCacheRepository {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn user_default() -> Self {
        Self::new(crate::user_data_directory().join("declarations-v1.json"))
    }
}

impl DeclarationCacheRepository for LocalDeclarationCacheRepository {
    fn load(&self) -> Result<Option<DeclarationCacheRecord>, String> {
        let mut input = match fs::File::open(&self.path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let mut text = String::new();
        input.read_to_string(&mut text).map_err(|e| e.to_string())?;
        serde_json::from_str(&text)
            .map(Some)
            .map_err(|error| format!("宣言キャッシュを読めません: {error}"))
    }

    fn save(&self, record: &DeclarationCacheRecord) -> Result<(), String> {
        let parent = self.path.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        let bytes = serde_json::to_vec(record).map_err(|e| e.to_string())?;
        let mut temporary = tempfile::NamedTempFile::new_in(parent).map_err(|e| e.to_string())?;
        temporary
            .write_all(&bytes)
            .and_then(|()| temporary.as_file().sync_all())
            .map_err(|e| e.to_string())?;
        temporary
            .persist(&self.path)
            .map_err(|error| error.error.to_string())?;
        Ok(())
    }

    fn clear(&self) -> Result<(), String> {
        match fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol_types::extension_ui::ChromeLayout;

    #[test]
    fn record_round_trips_and_malformed_data_is_reported() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("nest/declarations.json");
        let repository = LocalDeclarationCacheRepository::new(path.clone());
        assert!(repository.load().unwrap().is_none());
        let record = DeclarationCacheRecord {
            chrome_layout: ChromeLayout {
                top_bar: false,
                ..Default::default()
            },
            ..Default::default()
        };
        repository.save(&record).unwrap();
        assert_eq!(repository.load().unwrap(), Some(record));
        fs::write(&path, "not json").unwrap();
        assert!(repository.load().is_err());
        repository.clear().unwrap();
        assert!(repository.load().unwrap().is_none());
        repository.clear().unwrap();
    }
}
