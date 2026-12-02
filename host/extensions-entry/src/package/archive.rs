use super::*;

pub(super) fn read_archive(package: &Path) -> Result<BTreeMap<String, Vec<u8>>, PackageError> {
    let metadata = fs::metadata(package).map_err(PackageError::Io)?;
    if !metadata.is_file() {
        return Err(PackageError::Malformed("package が file でない".to_owned()));
    }
    if metadata.len() > MAX_PACKAGE_BYTES {
        return Err(PackageError::Malformed(format!(
            "package が大きすぎます（上限 {MAX_PACKAGE_BYTES} byte）"
        )));
    }
    let file = fs::File::open(package).map_err(PackageError::Io)?;
    let mut zip = zip::ZipArchive::new(file)
        .map_err(|error| PackageError::Malformed(format!("zip として読めません: {error}")))?;
    // `zip` 9.5.1 は同名 member を内部 map に集約するため、`len()` と `by_index()` からは
    // 2 つ目以降が見えない。後段の重複検査だけでは足りないので、走査前に拒否する。
    if zip.has_duplicate_names() {
        return Err(PackageError::Malformed(
            "package に同名の member がある".to_owned(),
        ));
    }
    if zip.len() > MAX_FILES {
        return Err(PackageError::Malformed(format!(
            "package の file 数が多すぎます（上限 {MAX_FILES}）"
        )));
    }
    let mut entries = BTreeMap::new();
    // case を区別しないファイルシステムでは `A.txt` と `a.txt` が同じ file になる。
    let mut folded = BTreeMap::new();
    let mut total = 0u64;
    for index in 0..zip.len() {
        let mut entry = zip
            .by_index(index)
            .map_err(|error| PackageError::Malformed(format!("member を読めません: {error}")))?;
        let name = member_name(&entry)?;
        if entry.is_dir() {
            continue;
        }
        if entry.is_symlink() {
            return Err(PackageError::Malformed(format!("symlink がある: {name}")));
        }
        if entry.size() > MAX_FILE_BYTES {
            return Err(PackageError::Malformed(format!(
                "{name} が大きすぎます（上限 {MAX_FILE_BYTES} byte）"
            )));
        }
        if let Some(previous) = folded.insert(name.to_lowercase(), name.clone()) {
            return Err(PackageError::Malformed(format!(
                "同じ file を指す path がある: {previous} と {name}"
            )));
        }
        // `entry.size()` は central directory の値であり、展開後の実際の長さを保証しない。
        // 上限を超えて読まないよう `take` で切り、超えたら失敗させる。
        let mut bytes = Vec::with_capacity(entry.size().min(MAX_FILE_BYTES) as usize);
        let read = io::Read::read_to_end(
            &mut io::Read::take(&mut entry, MAX_FILE_BYTES + 1),
            &mut bytes,
        )
        .map_err(|error| PackageError::Malformed(format!("{name} を読めません: {error}")))?;
        if read as u64 > MAX_FILE_BYTES {
            return Err(PackageError::Malformed(format!(
                "{name} が大きすぎます（上限 {MAX_FILE_BYTES} byte）"
            )));
        }
        total += bytes.len() as u64;
        if total > MAX_PACKAGE_BYTES {
            return Err(PackageError::Malformed(
                "package の展開後の大きさが上限を超えています".to_owned(),
            ));
        }
        if entries.insert(name.clone(), bytes).is_some() {
            return Err(PackageError::Malformed(format!(
                "重複した path がある: {name}"
            )));
        }
    }
    Ok(entries)
}

/// entry 名を検証して返す。directory entry の末尾 `/` は除く。
///
/// 規則は launcher（`apps/launcher/src/archive.rs`）が package に課すものと
/// 同じで、絶対 path・`..`・drive 指定・`\` を拒否する。
fn member_name(entry: &zip::read::ZipFile<'_, fs::File>) -> Result<String, PackageError> {
    let raw = std::str::from_utf8(entry.name_raw())
        .map_err(|_| PackageError::Malformed("member 名が UTF-8 でない".to_owned()))?;
    let name = raw.trim_end_matches('/');
    if name.is_empty()
        || name.len() > MAX_PATH_BYTES
        || name.starts_with('/')
        || raw.contains('\\')
        || name.contains(':')
        || name.split('/').any(|part| {
            part.is_empty()
                || part == "."
                || part == ".."
                || part.ends_with('.')
                || part.ends_with(' ')
        })
    {
        return Err(PackageError::Malformed(format!(
            "不正な path がある: {raw}"
        )));
    }
    Ok(name.to_owned())
}

pub(super) fn validate_member_path(path: &str) -> Result<(), PackageError> {
    if path == MANIFEST_NAME {
        return Err(PackageError::Malformed(format!(
            "{MANIFEST_NAME} は package の予約名である"
        )));
    }
    if path.is_empty()
        || path.len() > MAX_PATH_BYTES
        || path.starts_with('/')
        || path.contains('\\')
        || path.contains(':')
        || path.split('/').any(|part| {
            // Windows は path 要素の末尾の `.` と空白を取り除いて解決する。許可すると
            // `a.txt` と `a.txt.` が同じ file を指し、後から書いた内容で上書きされる。
            part.is_empty()
                || part == "."
                || part == ".."
                || part.ends_with('.')
                || part.ends_with(' ')
        })
    {
        return Err(PackageError::Malformed(format!("不正な path: {path}")));
    }
    Ok(())
}
