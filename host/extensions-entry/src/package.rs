//! `.snowfairy` package（zip + manifest）の読み込み。
//!
//! package の種別は manifest の `kind` が決める。拡張子や招待 file（`.snowfairy-host`）の
//! 名前では区別しない。読み込みは次の順で行い、途中で失敗したら配置を変えない。
//!
//! 1. zip として読み、member 名・重複・上限を検証する
//! 2. `manifest.json` の形（未知・欠落 field、型、値の範囲）を検証する
//! 3. `key_id` が信頼済み registry にあり、Ed25519 署名が正しいことを検証する
//! 4. manifest が宣言する全 file の SHA-256 を zip の内容と照合する
//! 5. manifest が要求する契約と版を Host の提供値と照合する
//! 6. 導入済みの置き場所へ展開し、目録へ宣言を登録する
//!
//! 署名が不正な package は目録にも載せない（manifest の `id` 自体を信頼できないため）。
//! 互換性がない package は展開せず、目録に「非互換」として登録する。

use std::{
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{
    ExtensionCatalog, ExtensionCatalogError, ExtensionEntry, ExtensionPackageId, ExtensionState,
    ExtensionVersion, Registration,
    compatibility::{ContractRequirement, HostContracts, Incompatibility},
    journal::{PendingOperation, PendingPhase},
    signature::{SignatureError, TrustedKeys},
};

/// manifest の schema。項目を増やすときは schema を上げ、旧 schema は受理しない。
pub const PACKAGE_SCHEMA: i64 = 1;

/// capability 宣言を含む package schema。schema 1 も読み取る。
pub const CAPABILITY_PACKAGE_SCHEMA: i64 = 2;

/// package 内で manifest を置く名前。manifest が宣言する file には使えない。
pub const MANIFEST_NAME: &str = "manifest.json";

/// `PackageError::Bundled` の機械可読な error code。同梱拡張の取り外し拒否を識別する。
pub const BUNDLED_EXTENSION: &str = "BUNDLED_EXTENSION";

/// package 1 つと、その展開後の合計の上限。読み込み時に確保する memory を決める。
const MAX_PACKAGE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_FILE_BYTES: u64 = 32 * 1024 * 1024;
const MAX_FILES: usize = 1024;
const MAX_PATH_BYTES: usize = 255;

const MANIFEST_FIELDS: [&str; 8] = [
    "schema",
    "kind",
    "id",
    "version",
    "requires",
    "files",
    "key_id",
    "signature",
];
/// 必須ではない manifest の field。省略時の意味（`bundled` は false）が決まっている
/// ため、旧 package もそのまま読める。
const OPTIONAL_MANIFEST_FIELDS: [&str; 2] = ["bundled", "dispatch"];
const REQUIREMENT_FIELDS: [&str; 3] = ["contract", "minimum", "maximum"];
const FILE_FIELDS: [&str; 2] = ["path", "sha256"];

/// package の種別。`.snowfairy` は同じ zip 形式で、manifest のこの値だけが種別を決める。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackageKind {
    /// 拡張 package。この crate が読み込む対象。
    Extension,
    /// 拡張ではない package。読み込みは別段階の責務であり、拡張としては扱わない。
    Host,
}

impl PackageKind {
    fn parse(value: &str) -> Option<Self> {
        match value {
            "extension" => Some(Self::Extension),
            "host" => Some(Self::Host),
            _ => None,
        }
    }
}

/// manifest が宣言する 1 file。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageFile {
    pub path: String,
    pub sha256: String,
}

/// 検証済み manifest。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageManifest {
    pub kind: PackageKind,
    pub id: ExtensionPackageId,
    pub version: ExtensionVersion,
    pub requires: Vec<ContractRequirement>,
    /// 拡張が利用を希望する能力。宣言だけでは権限を与えない。
    pub capabilities: Vec<PackageCapability>,
    /// Host に同梱される package の宣言。取り外し対象でないことを目録へ写す。
    /// 省略時は false。
    pub bundled: bool,
    /// dispatch 操作の能力と resource の宣言。省略時は承認も予約もしない。
    pub dispatch: Option<PackageDispatchPolicy>,
    pub files: Vec<PackageFile>,
}

/// dispatch 操作ごとの能力と、Host が実行前に予約する resource の宣言。
///
/// Host は操作名を解釈しない。宣言に無い操作は `default` を使い、`default` も
/// 無ければ承認を要求しない。
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PackageDispatchPolicy {
    pub operations: BTreeMap<String, String>,
    pub payload_capabilities: Vec<PayloadCapability>,
    pub default: Option<String>,
    /// 実行前に Host が使用中を確認する resource。操作名 → payload の field 名。
    pub resource_fields: BTreeMap<String, String>,
    /// Remote の Session に `host.manage` まで要求する操作。絶対 path を返す操作を
    /// 拡張が宣言する。Host は操作名を知らない。
    pub manage_operations: Vec<String>,
}

/// payload の中身で要求能力が変わる操作の宣言。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PayloadCapability {
    pub operation: String,
    /// payload の JSON pointer。`/request/action/action` のように `/` で区切る。
    pub pointer: String,
    /// pointer の値がこのいずれかなら `capability` を要求する。
    pub values: Vec<String>,
    pub capability: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackageCapability {
    pub id: crate::ContractId,
    pub version: semver::Version,
}

/// 署名と内容を検証した導入済み package のスナップショット。
/// 実行側は検証後に path を読み直さず、この bytes を使用する。
#[derive(Debug)]
pub struct VerifiedPackage {
    pub manifest: PackageManifest,
    pub files: BTreeMap<String, Vec<u8>>,
    manifest_digest: String,
    verified_id: ExtensionPackageId,
    verified_capabilities: Vec<PackageCapability>,
    signature_verified: bool,
}

#[derive(Clone, Copy)]
enum InstallPolicy {
    Explicit,
    Missing,
    BundledUpgrade,
    DevelopmentRefresh,
}

impl InstallPolicy {
    /// Host が同梱物として導入する登録か。この経路でだけ manifest の `bundled`
    /// 宣言を目録へ写す（利用者が手動で導入した package が同梱扱いにならないため）。
    fn is_bundled(self) -> bool {
        matches!(
            self,
            Self::Missing | Self::BundledUpgrade | Self::DevelopmentRefresh
        )
    }
}

impl VerifiedPackage {
    /// 署名省略の開発用 package と、信頼済み鍵で署名検証した package を区別する。
    pub fn signature_verified(&self) -> bool {
        self.signature_verified
    }
    /// 署名とファイルを検証した manifest の digest。承認を正確な package に結び付ける。
    pub fn manifest_digest(&self) -> &str {
        &self.manifest_digest
    }

    pub(crate) fn verified_id(&self) -> &ExtensionPackageId {
        &self.verified_id
    }
    pub(crate) fn declares(&self, capability: &PackageCapability) -> bool {
        self.verified_capabilities.contains(capability)
    }
}

/// 読み込みの結果。目録に載った宣言の内容を返す。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InstallOutcome {
    /// 展開し、目録へ導入済みの宣言を登録した。
    Installed {
        id: ExtensionPackageId,
        version: ExtensionVersion,
        enabled: bool,
    },
    /// 互換性がなく、展開しなかった。
    ///
    /// 目録に導入済みの実体が無ければ「非互換」として宣言し、あればその宣言を残す。
    /// 動いている版を、入れようとした非互換の版のために壊さないため。
    Incompatible {
        id: ExtensionPackageId,
        version: ExtensionVersion,
        reason: Incompatibility,
        /// 導入済みの宣言と実体を残したか。true なら目録は変えていない。
        kept_previous: bool,
    },
}

impl InstallOutcome {
    pub fn id(&self) -> &ExtensionPackageId {
        match self {
            Self::Installed { id, .. } | Self::Incompatible { id, .. } => id,
        }
    }

    pub fn is_installed(&self) -> bool {
        matches!(self, Self::Installed { .. })
    }
}

/// package の読み込みに失敗した。目録は変更していない。
#[derive(Debug)]
pub enum PackageError {
    /// package を読めない。
    Io(io::Error),
    /// zip・manifest の形が不正。
    Malformed(String),
    /// 署名・信頼済み registry が不正。宣言の `id` も信頼できないため目録に載せない。
    Signature(SignatureError),
    /// 拡張以外の package。読まずに拒否する。
    NotAnExtension(PackageKind),
    /// 目録で `bundled` の拡張の取り外し拒否（#463）。目録も実体も承認も変えていない。
    Bundled(ExtensionPackageId),
    /// 目録の読み書きに失敗した。
    Catalog(ExtensionCatalogError),
    /// 中断した導入・除去の回復に失敗した。目録と実体が食い違ったままである。
    ///
    /// 呼び出し側は目録を宣言として公開してはいけない。journal は残っているので、
    /// 次の起動で回復を再試行できる。
    Unrecovered { cause: String, recovery: String },
}

impl PackageError {
    /// 目録と実体が食い違ったまま残っているか。
    ///
    /// true の間は、目録を宣言として Client へ配ってはいけない。
    pub fn leaves_inconsistent_state(&self) -> bool {
        matches!(self, Self::Unrecovered { .. })
    }

    /// 安定した機械可読の error code。拒否理由を識別できるものだけが code を持つ。
    pub fn code(&self) -> Option<&'static str> {
        match self {
            Self::Bundled(_) => Some(BUNDLED_EXTENSION),
            _ => None,
        }
    }
}

impl std::fmt::Display for PackageError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "拡張 package を読めません: {error}"),
            Self::Malformed(message) => write!(formatter, "拡張 package が不正です: {message}"),
            Self::Signature(error) => {
                write!(formatter, "拡張 package の署名を検証できません: {error}")
            }
            Self::NotAnExtension(kind) => {
                write!(formatter, "拡張 package ではありません: {kind:?}")
            }
            Self::Bundled(id) => write!(
                formatter,
                "同梱の拡張は取り除けません: {id} ({BUNDLED_EXTENSION})"
            ),
            Self::Catalog(error) => write!(formatter, "{error}"),
            Self::Unrecovered { cause, recovery } => write!(
                formatter,
                "拡張の状態を回復できません（{recovery}）。元の失敗: {cause}"
            ),
        }
    }
}

impl std::error::Error for PackageError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(error) => Some(error),
            Self::Signature(error) => Some(error),
            Self::Catalog(error) => Some(error),
            Self::Malformed(_)
            | Self::NotAnExtension(_)
            | Self::Bundled(_)
            | Self::Unrecovered { .. } => None,
        }
    }
}

impl From<ExtensionCatalogError> for PackageError {
    fn from(error: ExtensionCatalogError) -> Self {
        Self::Catalog(error)
    }
}

impl From<crate::InvalidExtensionPackageId> for PackageError {
    fn from(error: crate::InvalidExtensionPackageId) -> Self {
        Self::Malformed(error.to_string())
    }
}

/// package の読み込みと、読み込んだ拡張の状態変更。
///
/// 信頼済み公開鍵と、Host が提供する契約の版を所有する。Host は
/// [`ExtensionLoader::repository`] を使い、信頼の起点を repository の
/// `tools/release/trusted-keys.json` だけに保つ。
pub struct ExtensionLoader {
    keys: TrustedKeys,
    contracts: HostContracts,
    allow_unsigned_development: bool,
}

mod archive;
mod loader;
mod manifest;
mod placement;
