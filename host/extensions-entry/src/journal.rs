//! 導入・除去の途中経過を記録し、中断した操作を起動時に回復する。
//!
//! 目録（宣言）と `installed/<id>/`（実体）は別の file なので、2 つの書き込みの間で
//! Host が終了すると食い違う。ここでは操作の開始時に「何をどこまで進めたか」と
//! 「操作前の宣言」を journal へ記録し、完了時に消す。起動時に [`recover`] が残った
//! 記録を見て、段階に応じて完了または取り消しを行う。
//!
//! 段階を持つのは、中断した位置によって戻すべき状態が違うため。
//!
//! - `Prepared`: 目録も実体も変えていない。記録を消すだけ。
//! - `CatalogWritten`: 目録だけ新しい。実体は旧版のまま（または無い）。宣言を取り消す。
//! - `BackedUp`: 旧実体を `.swap/<id>` へ退避した。実体を戻してから宣言を取り消す。
//! - `Swapped`: 新しい実体を置いた（除去なら実体を退避し終えた）。そのまま完了する。
//!
//! 回復は導入の lock を取得して行う。別の Host が導入中の操作を中断済みと誤認しない。
//! 同じ段階からの回復は冪等であり、回復中に再度落ちても次の起動で同じ結果になる。

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{ExtensionCatalog, ExtensionCatalogError, ExtensionEntry, ExtensionPackageId};

/// journal file の schema。項目を増やすときは上げ、旧 schema は回復せず失敗させる。
pub const JOURNAL_SCHEMA: u32 = 1;

const JOURNAL_FILE: &str = "journal.json";
/// 置き換え中の旧版を退避する directory。拡張 ID の namespace の外に置く。
pub(crate) const SWAP_DIR: &str = ".swap";
/// 展開中の一時 directory の接頭辞。
///
/// `installed/` 直下でこの prefix を持つ directory は、回復処理が残骸として削除する。
/// 拡張 ID としても予約する。
pub(crate) const STAGING_PREFIX: &str = ".staging-";
/// 導入の排他 file。
const LOCK_FILE: &str = "installed.lock";

/// 目録が返す配置解決の失敗は、そのまま目録の誤りとして扱う。
fn resolve<T>(
    result: Result<T, crate::InvalidExtensionPackageId>,
) -> Result<T, ExtensionCatalogError> {
    result.map_err(|_| ExtensionCatalogError::InvalidEntry)
}

/// 進行中の操作の種類。回復時に「実体を戻す」か「実体を捨てる」かを決める。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PendingOperation {
    Install,
    Remove,
}

/// 操作の進み具合。回復の判断はこの段階だけで決まる。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PendingPhase {
    /// 目録も実体も変えていない。
    Prepared,
    /// 目録を書いた。実体はまだ置き換えていない。
    CatalogWritten,
    /// 旧実体を `.swap/<id>` へ退避した。新しい実体はまだ置いていない。
    BackedUp,
    /// 新しい実体を置いた（除去なら実体を退避し終えた）。後片付けだけが残る。
    Swapped,
}

/// 1 件の未完了操作。`previous` は操作前の宣言（無ければ新規導入）。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingInstall {
    pub id: ExtensionPackageId,
    pub operation: PendingOperation,
    pub phase: PendingPhase,
    /// 操作前の宣言。取り消すときに戻す。`None` は目録に無かった（新規）。
    #[serde(default)]
    pub previous: Option<ExtensionEntry>,
    /// 操作の開始時に `installed/<id>/` があったか。
    ///
    /// rollback で実体を消してよいかの判断にだけ使う。開始時に無かった実体は、中断した
    /// 導入が置いた新しいものだけである。あった実体は、宣言が無くても勝手に消さない。
    #[serde(default)]
    pub target_existed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct JournalDocument {
    schema: u32,
    pending: Vec<PendingInstall>,
}

/// 導入の排他。同じ state directory を複数の入口が使っても、導入・回復を直列化する。
pub(crate) struct InstallLock(fs::File);

impl InstallLock {
    pub(crate) fn acquire(root: &Path) -> Result<Self, ExtensionCatalogError> {
        fs::create_dir_all(root).map_err(ExtensionCatalogError::Io)?;
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(root.join(LOCK_FILE))
            .map_err(ExtensionCatalogError::Io)?;
        file.lock().map_err(ExtensionCatalogError::Io)?;
        Ok(Self(file))
    }
}

impl Drop for InstallLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

/// 操作の開始を記録する。同じ `id` の記録は置き換える。
pub(crate) fn begin(
    root: &Path,
    id: &ExtensionPackageId,
    operation: PendingOperation,
    previous: Option<ExtensionEntry>,
) -> Result<(), ExtensionCatalogError> {
    let target_existed = resolve_existing(root, id)?.is_dir();
    let mut pending = load(root)?;
    pending.insert(
        id.clone(),
        PendingInstall {
            id: id.clone(),
            operation,
            phase: PendingPhase::Prepared,
            previous,
            target_existed,
        },
    );
    store(root, &pending)
}

/// `installed/<id>/` を、目録を開かずに解決する。
fn resolve_existing(
    root: &Path,
    id: &ExtensionPackageId,
) -> Result<PathBuf, ExtensionCatalogError> {
    if ExtensionPackageId::try_new(id.as_str()).is_err() {
        return Err(ExtensionCatalogError::InvalidEntry);
    }
    Ok(root.join("installed").join(id.as_str()))
}

/// 操作の段階を進める。記録が無ければ何もしない（完了済み）。
pub(crate) fn advance(
    root: &Path,
    id: &ExtensionPackageId,
    phase: PendingPhase,
) -> Result<(), ExtensionCatalogError> {
    let mut pending = load(root)?;
    let Some(record) = pending.get_mut(id) else {
        return Ok(());
    };
    // 段階は戻さない。呼び出し順の取り違えで回復の判断を揺らさないため。
    if phase > record.phase {
        record.phase = phase;
    }
    store(root, &pending)
}

/// 操作の完了を記録する。記録が無ければ何もしない。
pub(crate) fn finish(root: &Path, id: &ExtensionPackageId) -> Result<(), ExtensionCatalogError> {
    let mut pending = load(root)?;
    if pending.remove(id).is_none() {
        return Ok(());
    }
    store(root, &pending)
}

/// 中断した操作を回復する。導入の lock を取得してから行う。
pub(crate) fn recover(catalog: &mut ExtensionCatalog) -> Result<usize, ExtensionCatalogError> {
    let _lock = InstallLock::acquire(catalog.root())?;
    recover_locked(catalog)
}

/// lock を取得済みの呼び出し元向けの回復。
pub(crate) fn recover_locked(
    catalog: &mut ExtensionCatalog,
) -> Result<usize, ExtensionCatalogError> {
    let root = catalog.root().to_path_buf();
    let pending = load(&root)?;
    let recovered = pending.len();
    for (id, record) in pending {
        apply(catalog, &id, &record)?;
    }
    // 記録の無い残骸（journal を書く前後で落ちた場合）も片付ける。
    clean_leftovers(catalog)?;
    // 目録の写しを file と揃える。
    catalog.reload()?;
    // 回復し終えた記録を残さない。次の起動で同じ操作を取り消さないため。
    store(&root, &BTreeMap::new())?;
    Ok(recovered)
}

fn apply(
    catalog: &mut ExtensionCatalog,
    id: &ExtensionPackageId,
    record: &PendingInstall,
) -> Result<(), ExtensionCatalogError> {
    let target = resolve(catalog.installed_directory(id))?;
    let backup = swap_path(catalog.root(), id);
    match record.phase {
        // `swapped` より前は、すべて「操作前へ戻す」で揃える。
        //
        // 段階の記録と実際の書き込みの間で落ちると、記録は実際より 1 段階前になる
        // （例: 目録を書いた直後、`catalog_written` を記録する前に落ちる）。段階ごとに
        // 違う処理をすると、その窓で取り残す。どの段階からでも同じ rollback を行えば、
        // 記録が実際より遅れていても操作前の状態に戻せる。
        PendingPhase::Prepared | PendingPhase::CatalogWritten | PendingPhase::BackedUp => {
            // 退避した旧実体があれば戻す。`target` に新しい実体の一部が残っていても、
            // 旧版で置き換える。
            if backup.is_dir() {
                if target.is_dir() {
                    fs::remove_dir_all(&target).map_err(ExtensionCatalogError::Io)?;
                }
                move_directory(&backup, &target)?;
            } else if !record.target_existed && target.is_dir() {
                // 開始時に実体が無く、退避も無い。`target` にあるのは中断した導入が
                // 置いた新しい実体だけである（`place` 後、`swapped` 記録前）。
                // 宣言を戻すだけでは孤児として残るので、実体も消す。
                fs::remove_dir_all(&target).map_err(ExtensionCatalogError::Io)?;
            }
            restore_declaration(catalog, id, record.previous.clone())?;
        }
        PendingPhase::Swapped => {
            // 実体と宣言は確定している。退避した旧版だけを片付ける。除去も同じ段階を
            // 使うため、ここで宣言を触らない（既に「未導入」で書かれている）。
            if backup.is_dir() {
                fs::remove_dir_all(&backup).map_err(ExtensionCatalogError::Io)?;
            }
        }
    }
    Ok(())
}

fn restore_declaration(
    catalog: &mut ExtensionCatalog,
    id: &ExtensionPackageId,
    previous: Option<ExtensionEntry>,
) -> Result<(), ExtensionCatalogError> {
    let target = resolve(catalog.installed_directory(id))?;
    match previous {
        Some(entry) if entry.state.is_installed() && target.is_dir() => {
            catalog.register(entry)?;
        }
        // 操作前から未導入だった宣言は、その状態のまま戻す。`incompatible` の印を
        // `unavailable` で上書きすると、非互換だった事実を失う。
        Some(entry) if !entry.state.is_installed() => {
            catalog.register(entry)?;
        }
        // 導入済みだったが実体を戻せなかった。実体が無いのに「導入済み」とは言えない。
        // `bundled` の印は操作前の宣言から引き継ぐ。
        Some(entry) => {
            catalog.register(
                ExtensionEntry::new(
                    entry.id,
                    entry.version,
                    crate::ExtensionState::unavailable(),
                )
                .with_bundled(entry.bundled),
            )?;
        }
        None => catalog.forget(id)?,
    }
    Ok(())
}

/// journal に載っていない `.swap` と `.staging-*` を片付ける。
fn clean_leftovers(catalog: &mut ExtensionCatalog) -> Result<(), ExtensionCatalogError> {
    let root = catalog.root().to_path_buf();
    let swap = root.join(SWAP_DIR);
    if swap.is_dir() {
        for entry in fs::read_dir(&swap).map_err(ExtensionCatalogError::Io)? {
            let entry = entry.map_err(ExtensionCatalogError::Io)?;
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(id) = entry
                .file_name()
                .to_str()
                .and_then(|name| ExtensionPackageId::try_new(name.to_owned()).ok())
            else {
                continue;
            };
            let backup = swap_path(&root, &id);
            let target = resolve(catalog.installed_directory(&id))?;
            if target.is_dir() {
                fs::remove_dir_all(&backup).map_err(ExtensionCatalogError::Io)?;
            } else {
                move_directory(&backup, &target)?;
            }
        }
    }
    let installed = root.join("installed");
    if installed.is_dir() {
        for entry in fs::read_dir(&installed).map_err(ExtensionCatalogError::Io)? {
            let entry = entry.map_err(ExtensionCatalogError::Io)?;
            if entry
                .file_name()
                .to_string_lossy()
                .starts_with(STAGING_PREFIX)
            {
                fs::remove_dir_all(entry.path()).map_err(ExtensionCatalogError::Io)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn swap_path(root: &Path, id: &ExtensionPackageId) -> PathBuf {
    root.join(SWAP_DIR).join(id.as_str())
}

fn move_directory(from: &Path, to: &Path) -> Result<(), ExtensionCatalogError> {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(ExtensionCatalogError::Io)?;
    }
    match fs::rename(from, to) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::CrossesDevices => {
            copy_directory(from, to)?;
            fs::remove_dir_all(from).map_err(ExtensionCatalogError::Io)
        }
        Err(error) => Err(ExtensionCatalogError::Io(error)),
    }
}

fn copy_directory(from: &Path, to: &Path) -> Result<(), ExtensionCatalogError> {
    fs::create_dir_all(to).map_err(ExtensionCatalogError::Io)?;
    for entry in fs::read_dir(from).map_err(ExtensionCatalogError::Io)? {
        let entry = entry.map_err(ExtensionCatalogError::Io)?;
        let path = entry.path();
        let destination = to.join(entry.file_name());
        if path.is_dir() {
            copy_directory(&path, &destination)?;
        } else {
            fs::copy(&path, &destination).map_err(ExtensionCatalogError::Io)?;
        }
    }
    Ok(())
}

fn journal_path(root: &Path) -> PathBuf {
    root.join(JOURNAL_FILE)
}

fn load(
    root: &Path,
) -> Result<BTreeMap<ExtensionPackageId, PendingInstall>, ExtensionCatalogError> {
    let bytes = match fs::read(journal_path(root)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => return Err(ExtensionCatalogError::Io(error)),
    };
    let document: JournalDocument =
        serde_json::from_slice(&bytes).map_err(ExtensionCatalogError::Invalid)?;
    if document.schema != JOURNAL_SCHEMA {
        return Err(ExtensionCatalogError::UnsupportedSchema(document.schema));
    }
    let mut pending = BTreeMap::new();
    for record in document.pending {
        if pending.insert(record.id.clone(), record).is_some() {
            return Err(ExtensionCatalogError::InvalidEntry);
        }
    }
    Ok(pending)
}

fn store(
    root: &Path,
    pending: &BTreeMap<ExtensionPackageId, PendingInstall>,
) -> Result<(), ExtensionCatalogError> {
    fs::create_dir_all(root).map_err(ExtensionCatalogError::Io)?;
    if pending.is_empty() {
        match fs::remove_file(journal_path(root)) {
            Ok(()) => return Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(ExtensionCatalogError::Io(error)),
        }
    }
    let document = JournalDocument {
        schema: JOURNAL_SCHEMA,
        pending: pending.values().cloned().collect(),
    };
    let bytes = serde_json::to_vec_pretty(&document).map_err(ExtensionCatalogError::Invalid)?;
    let mut temporary = tempfile::NamedTempFile::new_in(root).map_err(ExtensionCatalogError::Io)?;
    {
        use io::Write;
        temporary
            .write_all(&bytes)
            .and_then(|()| temporary.as_file().sync_all())
            .map_err(ExtensionCatalogError::Io)?;
    }
    temporary
        .persist(journal_path(root))
        .map_err(|error| ExtensionCatalogError::Io(error.error))?;
    Ok(())
}

#[cfg(test)]
mod tests;
