use super::*;

impl HostExtensions {
    /// 同梱物を署名・互換性検証し、同じ署名者による新しい版へ更新する。
    pub(crate) fn install_bundled(&self, directory: &std::path::Path) -> Result<(), String> {
        self.install_bundled_with_refresh(directory, false)
    }

    pub(crate) fn install_bundled_with_refresh(
        &self,
        directory: &std::path::Path,
        development_refresh: bool,
    ) -> Result<(), String> {
        let entries = match std::fs::read_dir(directory) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error.to_string()),
        };
        let mut paths = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|error| error.to_string())?;
            let kind = entry.file_type().map_err(|error| error.to_string())?;
            if kind.is_file()
                && entry
                    .path()
                    .extension()
                    .is_some_and(|ext| ext == "snowfairy")
            {
                paths.push(entry.path());
                if paths.len() > 64 {
                    return Err("同梱拡張が多すぎます".to_owned());
                }
            }
        }
        paths.sort();
        if paths.is_empty() {
            return Ok(());
        }
        let loader = self.loader()?;
        let mut catalog = self.catalog_mut()?;
        let mut failures = Vec::new();
        for path in paths {
            let result = if development_refresh {
                loader.refresh_development_bundled(&mut catalog, &path, true)
            } else {
                loader.install_or_upgrade_bundled(&mut catalog, &path, true)
            };
            if let Err(error) = result {
                self.record_recovery_failure(&error);
                if error.leaves_inconsistent_state() {
                    return Err(error.to_string());
                }
                failures.push(error.to_string());
            }
        }
        if failures.is_empty() {
            Ok(())
        } else {
            Err(failures.join("; "))
        }
    }
}
