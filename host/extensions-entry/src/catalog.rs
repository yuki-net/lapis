use std::{
    collections::BTreeMap,
    fmt, fs, io,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};

use crate::{ExtensionPackageId, ExtensionState, ExtensionVersion, InvalidExtensionPackageId};

/// 目録 file の schema。
///
/// 項目を増やすときは schema を上げる。version 2 は `incompatible` を、version 3 は
/// `bundled` を足したもので、省略時の意味（false）が決まっているため version 1・2
/// も読める。読めない目録を空として扱わず、未知の schema は拒否する。これにより、
/// 新しい項目を書けない旧い入口へ目録を渡しても、宣言を黙って失わない。
pub const CATALOG_SCHEMA: u32 = 3;

/// 読める目録 schema。新しい順に並べる。
const READABLE_SCHEMAS: [u32; 3] = [3, 2, 1];

const CATALOG_FILE: &str = "catalog.json";
const LOCK_FILE: &str = "catalog.json.lock";
const INSTALLED_DIR: &str = "installed";
const DATA_DIR: &str = "data";

/// 目録に載る 1 件。package の実体とデータの置き場所は `id` から決まる。
///
/// 保存形式は `id` / `version` に `installed` / `enabled` / `incompatible` / `bundled` を
/// 並べた平坦な object とする。`incompatible` は互換照合に失敗した package を、
/// `bundled` は Host 同梱 package として導入された宣言を表し、どちらも導入前の
/// 目録を読めるよう省略時は `false` とみなす。
/// 読むときに未知の field と `enabled` かつ未導入の組み合わせを拒否する。
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ExtensionEntry {
    pub id: ExtensionPackageId,
    pub version: ExtensionVersion,
    #[serde(flatten)]
    pub state: ExtensionState,
    pub bundled: bool,
}

impl ExtensionEntry {
    pub fn new(id: ExtensionPackageId, version: ExtensionVersion, state: ExtensionState) -> Self {
        Self {
            id,
            version,
            state,
            bundled: false,
        }
    }

    /// 同梱 package として導入する宣言。
    pub fn bundled(
        id: ExtensionPackageId,
        version: ExtensionVersion,
        state: ExtensionState,
    ) -> Self {
        Self::new(id, version, state).with_bundled(true)
    }

    /// `bundled` の印だけを変える。状態遷移では印を引き継ぐ。
    pub const fn with_bundled(mut self, bundled: bool) -> Self {
        self.bundled = bundled;
        self
    }
}

impl<'de> Deserialize<'de> for ExtensionEntry {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Repr {
            id: ExtensionPackageId,
            version: ExtensionVersion,
            installed: bool,
            enabled: bool,
            #[serde(default)]
            incompatible: bool,
            #[serde(default)]
            bundled: bool,
        }

        let repr = Repr::deserialize(deserializer)?;
        let state = ExtensionState::from_parts(repr.installed, repr.enabled, repr.incompatible)
            .ok_or_else(|| serde::de::Error::custom("未導入の拡張を有効にはできません"))?;
        Ok(Self {
            id: repr.id,
            version: repr.version,
            state,
            bundled: repr.bundled,
        })
    }
}

/// `catalog.json` の保存形式。`extensions` は `id` の順に並べる。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogDocument {
    pub schema: u32,
    pub extensions: Vec<ExtensionEntry>,
}

/// 登録の結果。同じ宣言の再登録は `Unchanged` になり、file を書き換えない。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Registration {
    Created,
    Updated,
    Unchanged,
}

/// 目録の読み書きと、package・データの置き場所の解決。
///
/// ```text
/// <host state>/extensions/
///   catalog.json            目録（宣言の正本）
///   installed/<id>/         導入済み package の展開先（読み込みは別段階）
///   data/<id>/              拡張データの正本
/// ```
pub struct ExtensionCatalog {
    root: PathBuf,
    entries: BTreeMap<ExtensionPackageId, ExtensionEntry>,
}

impl ExtensionCatalog {
    /// `root` の目録を読む。file が無ければ空の目録として扱う。
    ///
    /// 壊れた file は空として扱わずに失敗させる。読み直せない目録を黙って
    /// 作り直すと、導入済み拡張の宣言を失うため。
    pub fn open(root: PathBuf) -> Result<Self, ExtensionCatalogError> {
        let entries = load_entries(&root)?;
        Ok(Self { root, entries })
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn entries(&self) -> impl Iterator<Item = &ExtensionEntry> {
        self.entries.values()
    }

    pub fn get(&self, id: &ExtensionPackageId) -> Option<&ExtensionEntry> {
        self.entries.get(id)
    }

    /// file から目録を読み直す。
    ///
    /// 同じ state directory を別の入口も使う。memory の写しだけで判断すると、他が書いた
    /// 宣言を見落とすため、状態を変える操作の前後で file を正本にする。
    pub fn reload(&mut self) -> Result<(), ExtensionCatalogError> {
        self.entries = load_entries(&self.root)?;
        Ok(())
    }

    /// 宣言を登録する。同じ `id`・`version`・状態の再登録は目録を変えない。
    ///
    /// 無効化や版の交代は目録の置き換えとして扱い、反映は入口の再起動で行う。
    /// これを冪等にするため、登録は現在の file を lock 内で読み直してから書く。
    /// 同じ宣言でも置き場所だけは用意し直し、途中で消えた directory を残さない。
    pub fn register(
        &mut self,
        entry: ExtensionEntry,
    ) -> Result<Registration, ExtensionCatalogError> {
        fs::create_dir_all(&self.root).map_err(ExtensionCatalogError::Io)?;
        let _lock = ExclusiveFile::acquire(&self.root.join(LOCK_FILE))?;
        let mut entries = load_entries(&self.root)?;
        let result = Self::insert(&mut entries, entry.clone());
        self.prepare_placement(&entry)?;
        if result != Registration::Unchanged {
            write_entries(&self.root, &entries)?;
        }
        self.entries = entries;
        Ok(result)
    }

    /// 有効状態だけを変える。
    ///
    /// 反映は入口の再起動で行う。未導入・非互換の拡張は有効にできないため `None` を
    /// 返し、目録を書き換えない。同じ状態への変更は `Registration::Unchanged`。
    ///
    /// 目録は memory の写しではなく lock 内で file から読み直す。別の入口が書いた
    /// 宣言を、古い memory の写しで上書きしないため。
    pub fn set_enabled(
        &mut self,
        id: &ExtensionPackageId,
        enabled: bool,
    ) -> Result<Option<Registration>, ExtensionCatalogError> {
        fs::create_dir_all(&self.root).map_err(ExtensionCatalogError::Io)?;
        let _lock = ExclusiveFile::acquire(&self.root.join(LOCK_FILE))?;
        let mut entries = load_entries(&self.root)?;
        let Some(current) = entries.get(id) else {
            self.entries = entries;
            return Ok(None);
        };
        if !current.state.is_installed() {
            self.entries = entries;
            return Ok(None);
        }
        let entry = ExtensionEntry::new(
            current.id.clone(),
            current.version.clone(),
            current.state.with_enabled(enabled),
        )
        .with_bundled(current.bundled);
        let result = Self::insert(&mut entries, entry.clone());
        self.prepare_placement(&entry)?;
        if result != Registration::Unchanged {
            write_entries(&self.root, &entries)?;
        }
        self.entries = entries;
        Ok(Some(result))
    }

    fn insert(
        entries: &mut BTreeMap<ExtensionPackageId, ExtensionEntry>,
        entry: ExtensionEntry,
    ) -> Registration {
        match entries.get(&entry.id) {
            Some(current) if current == &entry => Registration::Unchanged,
            Some(_) => {
                entries.insert(entry.id.clone(), entry);
                Registration::Updated
            }
            None => {
                entries.insert(entry.id.clone(), entry);
                Registration::Created
            }
        }
    }

    /// 目録から宣言を取り除く。導入に失敗した package の宣言を戻すためにだけ使う。
    ///
    /// データの置き場所と、その目録を指す file は残す。`register` と違い、失敗しても
    /// 元の宣言を失わないことを優先し、file を書けなければ memory の写しも変えない。
    pub(crate) fn forget(&mut self, id: &ExtensionPackageId) -> Result<(), ExtensionCatalogError> {
        let _lock = ExclusiveFile::acquire(&self.root.join(LOCK_FILE))?;
        let mut entries = load_entries(&self.root)?;
        if entries.remove(id).is_none() {
            self.entries = entries;
            return Ok(());
        }
        write_entries(&self.root, &entries)?;
        self.entries = entries;
        Ok(())
    }

    /// 導入済み package の展開先。読み書きは行わない。
    pub fn installed_directory(
        &self,
        id: &ExtensionPackageId,
    ) -> Result<PathBuf, InvalidExtensionPackageId> {
        directory_under(self.root.join(INSTALLED_DIR), id.as_str())
    }

    /// 拡張データの正本の置き場所。Client 側は再取得可能な cache にだけ持つ。
    pub fn data_directory(
        &self,
        id: &ExtensionPackageId,
    ) -> Result<PathBuf, InvalidExtensionPackageId> {
        directory_under(self.root.join(DATA_DIR), id.as_str())
    }

    /// 宣言に対応する directory を用意する。
    ///
    /// package の展開は別段階なので `installed/<id>/` はここで作らない。空の
    /// directory を置くと「package が入っている」と誤認させるため、実体を置く
    /// 段階が作る。データの置き場所だけを先に用意する。
    ///
    /// `create_dir_all` の成功だけでは実際に作られたと判断しない。Windows の予約
    /// デバイス名など、作成したように見せて何も作らない path があり、その状態で
    /// 目録を書くと拡張データの置き場所を失う。作成後に実在を確かめる。
    fn prepare_placement(&self, entry: &ExtensionEntry) -> Result<(), ExtensionCatalogError> {
        let data = self
            .data_directory(&entry.id)
            .map_err(|_| ExtensionCatalogError::InvalidEntry)?;
        fs::create_dir_all(&data).map_err(ExtensionCatalogError::Io)?;
        if !data.is_dir() {
            return Err(ExtensionCatalogError::InvalidEntry);
        }
        Ok(())
    }
}

/// `id` を directory 名として結合する。`ExtensionPackageId` は配置に使える文字だけを
/// 許すため、ここでの再検査は将来 ID の規則が緩んだ場合の防御になる。
fn directory_under(root: PathBuf, id: &str) -> Result<PathBuf, InvalidExtensionPackageId> {
    ExtensionPackageId::try_new(id).map_err(|_| InvalidExtensionPackageId)?;
    Ok(root.join(id))
}

fn catalog_path(root: &Path) -> PathBuf {
    root.join(CATALOG_FILE)
}

fn load_entries(
    root: &Path,
) -> Result<BTreeMap<ExtensionPackageId, ExtensionEntry>, ExtensionCatalogError> {
    let bytes = match fs::read(catalog_path(root)) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => return Err(ExtensionCatalogError::Io(error)),
    };
    let document: CatalogDocument =
        serde_json::from_slice(&bytes).map_err(ExtensionCatalogError::Invalid)?;
    if !READABLE_SCHEMAS.contains(&document.schema) {
        return Err(ExtensionCatalogError::UnsupportedSchema(document.schema));
    }
    // ID の検証は目録全体に掛かる。保存済みの ID が現在の規則（末尾 `.`・Windows
    // 予約デバイス名など）に合わない場合、その項目だけを黙って捨てずに目録全体を
    // 読めないものとして扱う。宣言を無言で失わないため。file は上書きしないので、
    // 規則に合う形へ直すか退避するまで元の値は残る。
    let mut entries = BTreeMap::new();
    for entry in document.extensions {
        if entries.insert(entry.id.clone(), entry).is_some() {
            return Err(ExtensionCatalogError::InvalidEntry);
        }
    }
    Ok(entries)
}

/// 目録を原子的に置き換える。書き込み途中の値を読ませない。
fn write_entries(
    root: &Path,
    entries: &BTreeMap<ExtensionPackageId, ExtensionEntry>,
) -> Result<(), ExtensionCatalogError> {
    let document = CatalogDocument {
        schema: CATALOG_SCHEMA,
        extensions: entries.values().cloned().collect(),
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
        .persist(catalog_path(root))
        .map_err(|error| ExtensionCatalogError::Io(error.error))?;
    Ok(())
}

/// 目録の読み書きを直列化する。同じ state directory を使う 2 つの入口が
/// 互いの宣言を失わないようにするためだけの排他。
struct ExclusiveFile(fs::File);

impl ExclusiveFile {
    fn acquire(path: &Path) -> Result<Self, ExtensionCatalogError> {
        let file = fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .map_err(ExtensionCatalogError::Io)?;
        file.lock().map_err(ExtensionCatalogError::Io)?;
        Ok(Self(file))
    }
}

impl Drop for ExclusiveFile {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

#[derive(Debug)]
/// 目録の読み書きに失敗した。`Invalid` は JSON、`UnsupportedSchema` は版の不一致。
pub enum ExtensionCatalogError {
    Io(io::Error),
    Invalid(serde_json::Error),
    UnsupportedSchema(u32),
    InvalidEntry,
}

impl fmt::Display for ExtensionCatalogError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "拡張の目録を読み書きできません: {error}"),
            Self::Invalid(error) => write!(formatter, "拡張の目録が不正です: {error}"),
            Self::UnsupportedSchema(schema) => {
                write!(formatter, "未対応の拡張目録 schema です: {schema}")
            }
            Self::InvalidEntry => formatter.write_str("拡張の目録に不正な項目があります"),
        }
    }
}

impl std::error::Error for ExtensionCatalogError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Invalid(error) => Some(error),
            Self::UnsupportedSchema(_) | Self::InvalidEntry => None,
        }
    }
}

#[cfg(test)]
mod tests;
