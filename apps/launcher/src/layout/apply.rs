use super::*;

/// `platform` と信頼済み鍵を明示して適用する。launcher とテストが使う。
pub(crate) fn apply_with_platform(
    root: &Path,
    candidate: &str,
    platform: &str,
    keys: &manifest::TrustedKeys,
    options: crate::ApplyOptions,
) -> Result<crate::Applied> {
    let _lock = Lock::try_acquire(root)?.ok_or_else(|| Error::new("別の処理が layout を使用中"))?;
    // 名前を先に検証し、候補の path を staging の外へ解決しない。
    let target = version_dir(root, candidate)?;
    let current = read_pointer(root)?;
    // version の比較は hash より先に行う。適用しない候補のために毎回 package を
    // 読み直さない。
    if let Some(current) = &current
        && !is_newer(candidate, current)
    {
        return Err(Error::new(format!(
            "現在の version ({current}) より新しくない: {candidate}"
        )));
    }
    let source = staging_dir(root).join(candidate);
    if !source.is_dir() {
        return Err(Error::new(format!(
            "適用候補がありません: {}",
            source.display()
        )));
    }
    let verified = manifest::verify_distribution(&source, keys)?;
    if verified.manifest.version != candidate {
        return Err(Error::new(format!(
            "staging の directory 名 ({candidate}) と manifest の version ({}) が違います",
            verified.manifest.version
        )));
    }
    if !verified.packages.contains_key(platform) {
        return Err(Error::new(format!(
            "platform の package がありません: {platform}"
        )));
    }
    if verified.manifest.breaking && !options.allow_breaking {
        return Err(Error::new("breaking な更新は同意が必要"));
    }
    std::fs::create_dir_all(versions_dir(root))
        .map_err(|error| Error::new(format!("versions を作れません: {error}")))?;
    let staged = tempfile::Builder::new()
        .prefix(".extract-")
        .tempdir_in(versions_dir(root))
        .map_err(|error| Error::new(format!("一時 directory を作れません: {error}")))?;
    // 複写した staged を再検証し、以後の展開はこの検証済みコピーだけを使う。
    for asset in verified.manifest.assets.values() {
        std::fs::copy(
            source.join(&asset.source),
            staged.path().join(&asset.source),
        )
        .map_err(|error| Error::new(format!("package を複写できません: {error}")))?;
    }
    std::fs::copy(
        source.join(MANIFEST_NAME),
        staged.path().join(MANIFEST_NAME),
    )
    .map_err(|error| Error::new(format!("manifest を複写できません: {error}")))?;
    let staged_verified = manifest::verify_distribution(staged.path(), keys)?;
    let package = staged_verified.packages.get(platform).ok_or_else(|| {
        Error::new(format!(
            "複写した manifest に platform の package がありません: {platform}"
        ))
    })?;
    // 展開が manifest や package 自身を上書きしないよう、保持する file 名を渡す。
    let mut reserved: Vec<&str> = vec![MANIFEST_NAME];
    reserved.extend(
        staged_verified
            .manifest
            .assets
            .values()
            .map(|asset| asset.source.as_str()),
    );
    archive::extract(package, staged.path(), &reserved)?;
    let mismatched = archive::mismatches(staged.path(), package, &reserved)?;
    if !mismatched.is_empty() {
        return Err(Error::new(format!(
            "展開結果が package と一致しません: {}",
            mismatched.join("; ")
        )));
    }
    // 展開済み directory を version として確定してから pointer を進める。
    let staged_path = staged.keep();
    let backup = replace_directory(&staged_path, &target)?;
    if let Err(error) = write_pointer(root, candidate) {
        restore_directory(&target, backup.as_deref());
        return Err(error);
    }
    if let Some(backup) = backup {
        let _ = std::fs::remove_dir_all(backup);
    }
    prune(root, candidate, current.as_deref());
    // 適用済みの候補は「未適用」ではないため staging から片付ける。失敗しても起動には
    // 影響しない。
    let _ = std::fs::remove_dir_all(&source);
    Ok(crate::Applied {
        version: candidate.to_owned(),
    })
}

fn replace_directory(source: &Path, target: &Path) -> Result<Option<PathBuf>> {
    if !target.exists() {
        std::fs::rename(source, target)
            .map_err(|error| Error::new(format!("version を配置できません: {error}")))?;
        return Ok(None);
    }
    let backup = tempfile::Builder::new()
        .prefix(".replace-")
        .tempdir_in(
            target
                .parent()
                .ok_or_else(|| Error::new("version の親がありません"))?,
        )
        .map_err(|error| Error::new(format!("退避先を作れません: {error}")))?
        .keep();
    std::fs::remove_dir(&backup)
        .map_err(|error| Error::new(format!("退避先を用意できません: {error}")))?;
    std::fs::rename(target, &backup)
        .map_err(|error| Error::new(format!("既存 version を退避できません: {error}")))?;
    if let Err(error) = std::fs::rename(source, target) {
        let _ = std::fs::rename(&backup, target);
        return Err(Error::new(format!("version を配置できません: {error}")));
    }
    Ok(Some(backup))
}

fn restore_directory(target: &Path, backup: Option<&Path>) {
    let Some(backup) = backup else {
        let _ = std::fs::remove_dir_all(target);
        return;
    };
    let _ = std::fs::remove_dir_all(target);
    let _ = std::fs::rename(backup, target);
}

/// 残す version を決めて directory を削除する。
///
/// 現行 + 前版の 2 世代を残す。削除するのは directory 名と manifest の `version` が
/// 一致する導入済み version だけであり、手動復旧で退避した `0.3.0.broken` のような
/// directory は残す。
fn prune(root: &Path, current: &str, previous: Option<&str>) {
    let mut keep = vec![current.to_owned()];
    match previous {
        Some(previous) if previous != current => keep.push(previous.to_owned()),
        _ => {
            // 同じ version を入れ直した場合は pointer から前版を知れないため、導入済みの
            // version を新しい順に補って 2 世代を割らない。
            for name in installed_versions_newest_first(root) {
                if keep.len() >= KEEP_VERSIONS {
                    break;
                }
                if name != current {
                    keep.push(name);
                }
            }
        }
    }
    let directory = versions_dir(root);
    let Ok(entries) = std::fs::read_dir(&directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if keep.contains(&name) || !path.is_dir() || name.starts_with('.') {
            continue;
        }
        if installed_version(&path).as_deref() != Some(name.as_str()) {
            continue;
        }
        let _ = std::fs::remove_dir_all(&path);
    }
}

fn installed_versions_newest_first(root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(versions_dir(root)) else {
        return Vec::new();
    };
    let mut found: Vec<(String, std::time::SystemTime)> = entries
        .flatten()
        .filter(|entry| entry.path().is_dir())
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                return None;
            }
            if installed_version(&entry.path()).as_deref() != Some(name.as_str()) {
                return None;
            }
            let modified = entry
                .metadata()
                .and_then(|metadata| metadata.modified())
                .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
            Some((name, modified))
        })
        .collect();
    found.sort_by(|left, right| right.1.cmp(&left.1).then_with(|| right.0.cmp(&left.0)));
    found.into_iter().map(|(name, _)| name).collect()
}

fn installed_version(directory: &Path) -> Option<String> {
    let raw = std::fs::read(directory.join(MANIFEST_NAME)).ok()?;
    manifest::parse(&raw).ok().map(|manifest| manifest.version)
}

/// `candidate` が `current` より新しいか。比較できない形式では、同じでなければ適用する。
pub(crate) fn is_newer(candidate: &str, current: &str) -> bool {
    match (
        semver::Version::parse(candidate),
        semver::Version::parse(current),
    ) {
        (Ok(candidate), Ok(current)) => candidate > current,
        _ => candidate != current,
    }
}
