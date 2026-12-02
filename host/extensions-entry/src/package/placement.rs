use super::archive::validate_member_path;
use super::*;

/// 除去のために実体を `.swap/<id>` へ退避する。実体が無ければ何もしない。
pub(super) fn backup_removal(
    catalog: &ExtensionCatalog,
    id: &ExtensionPackageId,
) -> Result<(), PackageError> {
    let target = catalog.installed_directory(id)?;
    if !target.is_dir() {
        return Ok(());
    }
    let backup = swap_path(catalog.root(), id);
    if let Some(parent) = backup.parent() {
        fs::create_dir_all(parent).map_err(PackageError::Io)?;
    }
    remove_directory(&backup)?;
    fs::rename(&target, &backup).map_err(PackageError::Io)
}

pub(super) fn remove_directory(path: &Path) -> Result<(), PackageError> {
    match fs::remove_dir_all(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(PackageError::Io(error)),
    }
}

pub(super) fn read_installed_file(directory: &Path, name: &str) -> Result<Vec<u8>, PackageError> {
    if name != MANIFEST_NAME {
        validate_member_path(name)?;
    }
    let mut path = directory.to_path_buf();
    if fs::symlink_metadata(&path)
        .map_err(PackageError::Io)?
        .file_type()
        .is_symlink()
    {
        return Err(PackageError::Malformed("導入先が symlink です".to_owned()));
    }
    for part in name.split('/') {
        path.push(part);
        if fs::symlink_metadata(&path)
            .map_err(PackageError::Io)?
            .file_type()
            .is_symlink()
        {
            return Err(PackageError::Malformed(format!(
                "symlink は読み込めません: {name}"
            )));
        }
    }
    let file = fs::File::open(&path).map_err(PackageError::Io)?;
    if !file.metadata().map_err(PackageError::Io)?.is_file() {
        return Err(PackageError::Malformed(format!(
            "file ではありません: {name}"
        )));
    }
    let mut bytes = Vec::new();
    io::Read::read_to_end(&mut io::Read::take(file, MAX_FILE_BYTES + 1), &mut bytes)
        .map_err(PackageError::Io)?;
    if bytes.len() as u64 > MAX_FILE_BYTES {
        return Err(PackageError::Malformed(format!(
            "file が大きすぎます: {name}"
        )));
    }
    Ok(bytes)
}

/// package の file 名 → 内容。zip member の検証をここで済ませる。
pub(super) fn stage(
    catalog: &ExtensionCatalog,
    manifest: &PackageManifest,
    archive: &BTreeMap<String, Vec<u8>>,
) -> Result<PathBuf, PackageError> {
    let target = catalog.installed_directory(&manifest.id)?;
    let parent = target
        .parent()
        .ok_or_else(|| PackageError::Malformed("展開先を解決できない".to_owned()))?;
    fs::create_dir_all(parent).map_err(PackageError::Io)?;
    let staging = tempfile::Builder::new()
        .prefix(".staging-")
        .tempdir_in(parent)
        .map_err(PackageError::Io)?;
    // 起動時に署名と契約を再検証できるよう、検証済み manifest も実体と保存する。
    let manifest_bytes = archive
        .get(MANIFEST_NAME)
        .ok_or_else(|| PackageError::Malformed(format!("{MANIFEST_NAME} がない")))?;
    fs::write(staging.path().join(MANIFEST_NAME), manifest_bytes).map_err(PackageError::Io)?;
    for file in &manifest.files {
        let bytes = archive
            .get(&file.path)
            .ok_or_else(|| PackageError::Malformed(format!("{} がない", file.path)))?;
        let path = staging.path().join(&file.path);
        if let Some(directory) = path.parent() {
            fs::create_dir_all(directory).map_err(PackageError::Io)?;
        }
        fs::write(&path, bytes).map_err(PackageError::Io)?;
    }
    Ok(staging.keep())
}

/// 旧版の実体を `.swap/<id>` へ退避する。新しい実体はまだ置かない。
///
/// 退避先は `<root>/.swap/<id>` とする。`installed/<id>` の隣に固定名で置くと、その名前が
/// 別の拡張 ID と衝突し得るため、ID の namespace の外へ逃がす。名前は導入の lock 内で
/// だけ使うので固定でよい。
pub(super) fn backup(
    catalog: &ExtensionCatalog,
    id: &ExtensionPackageId,
) -> Result<(), PackageError> {
    let target = catalog.installed_directory(id)?;
    let previous = swap_path(catalog.root(), id);
    if let Some(parent) = previous.parent() {
        fs::create_dir_all(parent).map_err(PackageError::Io)?;
    }
    remove_directory(&previous)?;
    if target.is_dir() {
        fs::rename(&target, &previous).map_err(PackageError::Io)?;
    }
    Ok(())
}

/// 用意した一時 directory を導入済みの置き場所へ置く。
///
/// 先に [`backup`] で旧版を退避しておく。置けなかった場合は退避した旧版を元の場所へ
/// 戻し、失敗を返す。呼び出し側は journal の段階を使って同じ復元をやり直せる。
pub(super) fn place(
    catalog: &ExtensionCatalog,
    id: &ExtensionPackageId,
    staged: &Path,
) -> Result<(), PackageError> {
    let target = catalog.installed_directory(id)?;
    let previous = swap_path(catalog.root(), id);
    if let Err(error) = fs::rename(staged, &target) {
        if previous.is_dir() {
            // 新しい実体を置けなかった。退避した旧版を元の場所へ戻す。
            if fs::rename(&previous, &target).is_err() {
                eprintln!(
                    "拡張 {id} の旧版を戻せませんでした。退避先は {} に残っています",
                    previous.display()
                );
            }
        }
        return Err(PackageError::Io(error));
    }
    Ok(())
}

pub(super) fn swap_path(root: &Path, id: &ExtensionPackageId) -> PathBuf {
    crate::journal::swap_path(root, id)
}

/// 同じ package の同時導入を直列化する。回復と同じ lock を使い、導入中の操作を
/// 別の入口が中断済みと誤認しないようにする。
pub(super) fn lock_install(root: &Path) -> Result<crate::journal::InstallLock, PackageError> {
    crate::journal::InstallLock::acquire(root).map_err(PackageError::Catalog)
}
