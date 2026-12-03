//! インストール layout と、staging 済み package の適用。
//!
//! 定数と規則は `tools/release/layout.py` と同じものを使う。launcher は version の
//! 探索や保持数を独自に決めない。pointer が壊れている場合は何も展開せずに停止し、
//! 勝手に作り直さない。

use std::fs::File;
use std::path::{Path, PathBuf};

use crate::archive;
use crate::manifest::{self, MANIFEST_NAME};

pub(crate) const POINTER_NAME: &str = "current.json";
pub(crate) const POINTER_SCHEMA: i64 = 1;
pub(crate) const LOCK_NAME: &str = ".layout.lock";
pub(crate) const VERSIONS_DIR: &str = "versions";
pub(crate) const STAGING_DIR: &str = "staging";
pub(crate) const KEEP_VERSIONS: usize = 2;

use crate::{Error, Result};

pub(crate) fn pointer_path(root: &Path) -> PathBuf {
    root.join(POINTER_NAME)
}

pub(crate) fn versions_dir(root: &Path) -> PathBuf {
    root.join(VERSIONS_DIR)
}

pub(crate) fn version_dir(root: &Path, version: &str) -> Result<PathBuf> {
    validate_name(version, "version")?;
    Ok(versions_dir(root).join(version))
}

pub(crate) fn staging_dir(root: &Path) -> PathBuf {
    root.join(STAGING_DIR)
}

fn validate_name(value: &str, label: &str) -> Result<()> {
    if value.is_empty()
        || value.contains('/')
        || value.contains('\\')
        || matches!(value, "." | "..")
    {
        return Err(Error::new(format!(
            "{label} を directory 名に使えない: {value:?}"
        )));
    }
    Ok(())
}

/// 現在 version を返す。pointer が無ければ `None`、壊れていれば error。
pub(crate) fn read_pointer(root: &Path) -> Result<Option<String>> {
    let path = pointer_path(root);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(Error::new(format!("pointer を読めません: {error}"))),
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let value: serde_json::Value = serde_json::from_str(text)
        .map_err(|error| Error::new(format!("pointer が JSON でない: {error}")))?;
    let object = value
        .as_object()
        .filter(|object| {
            object.len() == 2 && object.contains_key("schema") && object.contains_key("version")
        })
        .ok_or_else(|| Error::new(format!("pointer の field が不正: {}", path.display())))?;
    if object["schema"].as_i64() != Some(POINTER_SCHEMA) {
        return Err(Error::new(format!(
            "pointer の schema が不正: {}",
            path.display()
        )));
    }
    let version = object["version"]
        .as_str()
        .filter(|value| !value.is_empty())
        .ok_or_else(|| Error::new(format!("pointer の version が不正: {}", path.display())))?;
    Ok(Some(version.to_owned()))
}

/// pointer を原子的に置き換える。書き込み途中の値を見せない。
pub(crate) fn write_pointer(root: &Path, version: &str) -> Result<()> {
    let target = version_dir(root, version)?;
    if !target.is_dir() {
        return Err(Error::new(format!(
            "version directory がありません: {}",
            target.display()
        )));
    }
    std::fs::create_dir_all(root)
        .map_err(|error| Error::new(format!("install root を作れません: {error}")))?;
    let payload = format!(
        "{{\"schema\":{POINTER_SCHEMA},\"version\":{}}}\n",
        json_string(version)
    );
    let mut temporary = tempfile::Builder::new()
        .prefix(".current-")
        .suffix(".tmp")
        .tempfile_in(root)
        .map_err(|error| Error::new(format!("pointer を書けません: {error}")))?;
    use std::io::Write;
    temporary
        .write_all(payload.as_bytes())
        .and_then(|()| temporary.as_file().sync_all())
        .map_err(|error| Error::new(format!("pointer を書けません: {error}")))?;
    temporary
        .persist(pointer_path(root))
        .map_err(|error| Error::new(format!("pointer を置き換えられません: {error}")))?;
    Ok(())
}

fn json_string(value: &str) -> String {
    serde_json::to_string(value).expect("string は常に JSON にできる")
}

/// root 単位の排他。install 中の別処理と重ならないようにする。
///
/// 獲得できなければ `None` を返す。launcher は起動を止めないため、待たずに今回の
/// 適用を見送る。
pub(crate) struct Lock {
    file: File,
}

impl Lock {
    pub(crate) fn try_acquire(root: &Path) -> Result<Option<Self>> {
        std::fs::create_dir_all(root)
            .map_err(|error| Error::new(format!("install root を作れません: {error}")))?;
        let file = File::options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join(LOCK_NAME))
            .map_err(|error| Error::new(format!("layout の lock を開けません: {error}")))?;
        match file.try_lock() {
            Ok(()) => Ok(Some(Self { file })),
            Err(std::fs::TryLockError::WouldBlock) => Ok(None),
            Err(std::fs::TryLockError::Error(error)) => Err(Error::new(format!(
                "layout の lock を取得できません: {error}"
            ))),
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = self.file.unlock();
    }
}

/// staging に置かれた適用候補（directory 名 = version）を新しい順に返す。
pub(crate) fn candidates(root: &Path) -> Result<Vec<String>> {
    let directory = staging_dir(root);
    let entries = match std::fs::read_dir(&directory) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(error) => {
            return Err(Error::new(format!(
                "staging を読めません ({}): {error}",
                directory.display()
            )));
        }
    };
    let mut found = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| Error::new(format!("staging を読めません: {error}")))?;
        if !entry
            .file_type()
            .map_err(|error| Error::new(format!("staging を読めません: {error}")))?
            .is_dir()
        {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if manifest::validate_version(&name).is_err() {
            continue;
        }
        let modified = entry
            .metadata()
            .and_then(|metadata| metadata.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
        found.push((name, modified));
    }
    found.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| right.0.cmp(&left.0)));
    Ok(found.into_iter().map(|(name, _)| name).collect())
}

/// `staging/<version>/` に置いた適用候補。directory 名と manifest の version が一致し、
/// 署名と SHA-256 を検証できたものだけを返す。
/// `staging/<version>/` に置いた適用候補。directory 名と manifest の version が一致し、
/// 署名と SHA-256 を検証できたものだけを返す。
pub(crate) fn staged_with_keys(
    root: &Path,
    version: &str,
    keys: &manifest::TrustedKeys,
) -> Result<Option<crate::Staged>> {
    validate_name(version, "version")?;
    let directory = staging_dir(root).join(version);
    if !directory.is_dir() {
        return Ok(None);
    }
    let verified = manifest::verify_distribution(&directory, keys)?;
    if verified.manifest.version != version {
        return Err(Error::new(format!(
            "staging の directory 名 ({version}) と manifest の version ({}) が違います",
            verified.manifest.version
        )));
    }
    Ok(Some(crate::Staged {
        version: version.to_owned(),
        breaking: verified.manifest.breaking,
        directory,
    }))
}

/// 配布物を検証して `staging/<version>/` へ原子的に置く。
///
/// 置くのは検証済みの manifest と package の複写だけであり、pointer も versions も
/// 変えない。同じ version の staging が既にある場合は置き換える（未完了の download を
/// 残さない）。現行 version と同じか古い配布物は置かない。
pub(crate) fn stage_with_keys(
    root: &Path,
    distribution: &Path,
    keys: &manifest::TrustedKeys,
    options: crate::StageOptions,
) -> Result<crate::Staged> {
    let verified = manifest::verify_distribution(distribution, keys)?;
    let version = verified.manifest.version.clone();
    validate_name(&version, "version")?;
    if verified.manifest.breaking && !options.allow_breaking {
        return Err(Error::new("breaking な更新は同意が必要"));
    }
    let _lock = Lock::try_acquire(root)?.ok_or_else(|| Error::new("別の処理が layout を使用中"))?;
    if let Some(current) = read_pointer(root)?
        && !is_newer(&version, &current)
    {
        return Err(Error::new(format!(
            "現在の version ({current}) より新しくない: {version}"
        )));
    }
    let directory = staging_dir(root);
    std::fs::create_dir_all(&directory)
        .map_err(|error| Error::new(format!("staging を作れません: {error}")))?;
    // 一時 directory に複写してから rename する。途中の download を候補として見せない。
    let temporary = tempfile::Builder::new()
        .prefix(".staging-")
        .tempdir_in(&directory)
        .map_err(|error| Error::new(format!("staging の一時 directory を作れません: {error}")))?;
    for asset in verified.manifest.assets.values() {
        std::fs::copy(
            distribution.join(&asset.source),
            temporary.path().join(&asset.source),
        )
        .map_err(|error| Error::new(format!("package を複写できません: {error}")))?;
    }
    std::fs::copy(
        distribution.join(MANIFEST_NAME),
        temporary.path().join(MANIFEST_NAME),
    )
    .map_err(|error| Error::new(format!("manifest を複写できません: {error}")))?;
    // 複写した staged を再検証する。検証後に差し替えられた package を候補にしない。
    let staged_verified = manifest::verify_distribution(temporary.path(), keys)?;
    if staged_verified.manifest.version != version {
        return Err(Error::new(format!(
            "複写した manifest の version ({}) が違います",
            staged_verified.manifest.version
        )));
    }
    let target = directory.join(&version);
    if target.exists() {
        std::fs::remove_dir_all(&target)
            .map_err(|error| Error::new(format!("古い staging を消せません: {error}")))?;
    }
    let staged = temporary.keep();
    std::fs::rename(&staged, &target).map_err(|error| {
        let _ = std::fs::remove_dir_all(&staged);
        Error::new(format!("staging を配置できません: {error}"))
    })?;
    Ok(crate::Staged {
        version,
        breaking: staged_verified.manifest.breaking,
        directory: target,
    })
}

/// 実行する app の file 名。package は Desktop と同梱 Host を含む。
pub(crate) fn app_executable(root: &Path, version: &str) -> Result<PathBuf> {
    Ok(protocol_types::app_identity::DESKTOP.executable_path(&version_dir(root, version)?))
}

/// `versions/<version>/` の manifest が pointer の version と一致するか。
///
/// 起動のたびに全 package を hash しない。展開内容の照合は `python -m tools.release
/// verify --source <install root>` が行う。
pub(crate) fn installed_version_matches(root: &Path, version: &str) -> Result<bool> {
    let directory = version_dir(root, version)?;
    let raw = match std::fs::read(directory.join(MANIFEST_NAME)) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(error) => return Err(Error::new(format!("manifest を読めません: {error}"))),
    };
    let manifest = manifest::parse(&raw)?;
    Ok(manifest.version == version)
}

mod apply;

#[cfg(test)]
mod tests;

pub(crate) use apply::{apply_with_platform, is_newer};
