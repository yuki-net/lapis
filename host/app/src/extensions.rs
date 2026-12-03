//! 拡張の入口を Host の公開操作へ接続する。
//!
//! 目録は Host のデータ領域にだけ置き、Client へは現在値を宣言として返す。
//! `host.extensions.list` は `extensions.read` を要求する読み取りで、状態を変えない。
//!
//! `.snowfairy` package の読み込みと有効化・無効化は Host の管理操作であり、標準入力から
//! 行う（`host/README.md`）。反映は入口の再起動で行うため、読み込み・状態変更は目録の
//! 宣言を書き換えるだけにする。

use std::sync::Mutex;

use host_extension_runtime::supervisor::ComponentImage;
use host_extensions_entry::{
    ContractId, ExtensionCatalog, ExtensionDeclarations, ExtensionLoader, ExtensionPackageId,
    HostContracts, InstallOutcome, Registration, TrustedKeys,
};
use protocol_wire::{HostExtension, HostExtensionsListResponse};

/// Host が起動時に読み込んだ拡張の目録。
pub(crate) struct HostExtensions {
    catalog: Catalog,
    loader: Loader,
    worker_executable: Option<std::path::PathBuf>,
    /// 回復に失敗して、目録と実体が食い違ったまま残っている理由。
    ///
    /// ここが `Some` の間は目録を宣言として配らない。実体の無い「導入済み」や、
    /// 実体が旧版なのに宣言が新版、という状態を Client に見せないため。
    inconsistent: Mutex<Option<String>>,
    runtime_packages:
        Mutex<std::collections::BTreeMap<String, host_extensions_entry::VerifiedPackage>>,
    permissions_directory: Option<std::path::PathBuf>,
    #[cfg(windows)]
    supports_pty: bool,
}

enum Catalog {
    /// state directory を持たない Host。拡張も持たない。
    Absent,
    Ready(Mutex<ExtensionCatalog>),
    /// 目録を読めなかった。file は残し、宣言の要求にだけエラーを返す。
    Unreadable(String),
}

enum Loader {
    Ready(ExtensionLoader),
    /// 信頼済み公開鍵を読めなかった。目録の読み取りは続け、読み込みだけを拒否する。
    Unavailable(String),
}

pub(crate) struct StartupContribution {
    pub(crate) payload: protocol_wire::HostExtensionContributions,
    pub(crate) requires_runtime: bool,
}

type StartupExtensions = (
    Vec<ComponentImage>,
    Vec<StartupContribution>,
    Vec<String>,
    Vec<String>,
    std::collections::BTreeMap<String, String>,
    Vec<ComponentImage>,
);

#[cfg(windows)]
fn declares_pty_contract(package: &host_extensions_entry::VerifiedPackage) -> bool {
    let version = semver::Version::new(1, 0, 0);
    package.manifest.requires.iter().any(|requirement| {
        requirement.contract.as_str() == "snowfairy.process.pty"
            && requirement.minimum.cmp_precedence(&version).is_le()
            && requirement.maximum.cmp_precedence(&version).is_ge()
    })
}

impl StartupContribution {
    pub(crate) fn available(&self, active: &[String]) -> bool {
        !self.requires_runtime || active.contains(&self.payload.extension_id)
    }
}

/// ローカル管理者が指定した発行者鍵だけを組み込み鍵へ追加する。
fn trusted_keys(directory: Option<&std::path::Path>) -> Result<TrustedKeys, String> {
    use std::io::Read;
    const MAX_REGISTRY_BYTES: u64 = 1024 * 1024;
    let mut keys = TrustedKeys::repository().map_err(|error| error.to_string())?;
    let Some(directory) = directory else {
        return Ok(keys);
    };
    let path = directory.join("extensions").join("trusted-keys.json");
    let file = match std::fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(keys),
        Err(error) => return Err(error.to_string()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_REGISTRY_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() as u64 > MAX_REGISTRY_BYTES {
        return Err("拡張の信頼済み鍵一覧が大きすぎます".to_owned());
    }
    keys.add_registry(&bytes)
        .map_err(|error| error.to_string())?;
    Ok(keys)
}

mod catalog;
mod install;
mod load;
mod runtime;
mod startup;
#[cfg(test)]
mod tests;
