use std::path::Path;

use serde_json::Value;
use sha2::{Digest, Sha256};

use super::archive::read_archive;
use super::manifest::{parse_manifest, verify_files};
use super::placement::{
    backup, backup_removal, lock_install, place, read_installed_file, remove_directory, stage,
    swap_path,
};
use super::*;

impl ExtensionLoader {
    /// repository の registry と、この Host が提供する契約を使う。
    pub fn repository() -> Result<Self, SignatureError> {
        Ok(Self {
            keys: TrustedKeys::repository()?,
            contracts: HostContracts::current(),
            allow_unsigned_development: false,
        })
    }

    /// Host 管理者が明示した発行者鍵を、組み込みの信頼済み鍵に追加する。
    pub fn repository_with_additional_keys(raw: &[u8]) -> Result<Self, SignatureError> {
        let mut keys = TrustedKeys::repository()?;
        keys.add_registry(raw)?;
        Ok(Self {
            keys,
            contracts: HostContracts::current(),
            allow_unsigned_development: false,
        })
    }

    /// 信頼済み公開鍵と提供する契約を明示して作る。検証規則を確かめるテストが使う。
    pub fn new(keys: TrustedKeys, contracts: HostContracts) -> Self {
        Self {
            keys,
            contracts,
            allow_unsigned_development: false,
        }
    }

    /// 明示的なローカル開発時のみ署名のない package を許可する。
    /// 署名がある場合は開発時も必ず検証する。
    pub fn allow_unsigned_local_development(mut self) -> Self {
        self.allow_unsigned_development = true;
        self
    }

    /// 導入済み package の署名・目録・契約・各 file を再検証する。
    /// 旧版で manifest を保存していない package は再導入が必要。
    pub fn load_installed(
        &self,
        catalog: &mut ExtensionCatalog,
        id: &ExtensionPackageId,
    ) -> Result<VerifiedPackage, PackageError> {
        self.read_installed(catalog, id, true)
    }

    /// 署名と内容を検証して能力を表示する。実行互換性は付与しない。
    pub fn inspect_installed(
        &self,
        catalog: &mut ExtensionCatalog,
        id: &ExtensionPackageId,
    ) -> Result<VerifiedPackage, PackageError> {
        self.read_installed(catalog, id, false)
    }

    /// 表示用に読み取った package が現在の Host で実行可能かを照合する。
    pub fn is_compatible(&self, package: &VerifiedPackage) -> bool {
        self.contracts.check(&package.manifest.requires).is_ok()
    }

    fn read_installed(
        &self,
        catalog: &mut ExtensionCatalog,
        id: &ExtensionPackageId,
        require_compatible: bool,
    ) -> Result<VerifiedPackage, PackageError> {
        let _lock = lock_install(catalog.root())?;
        crate::journal::recover_locked(catalog)?;
        catalog.reload()?;
        let entry = catalog
            .get(id)
            .ok_or_else(|| PackageError::Malformed(format!("拡張が目録にありません: {id}")))?;
        if !entry.state.is_installed() {
            return Err(PackageError::Malformed(format!(
                "拡張が導入されていません: {id}"
            )));
        }
        let directory = catalog.installed_directory(id)?;
        let raw = read_installed_file(&directory, MANIFEST_NAME)?;
        let manifest = parse_manifest(&raw, &self.keys, self.allow_unsigned_development)?;
        if manifest.kind != PackageKind::Extension {
            return Err(PackageError::NotAnExtension(manifest.kind));
        }
        if &manifest.id != id || manifest.version != entry.version {
            return Err(PackageError::Malformed(
                "目録と manifest が一致しません".to_owned(),
            ));
        }
        if manifest.files.len() >= MAX_FILES {
            return Err(PackageError::Malformed(
                "package の file 数が上限を超えています".to_owned(),
            ));
        }
        if require_compatible {
            self.contracts
                .check(&manifest.requires)
                .map_err(|error| PackageError::Malformed(format!("拡張が非互換です: {error}")))?;
        }
        let mut total = raw.len() as u64;
        let mut files = BTreeMap::new();
        for file in &manifest.files {
            let bytes = read_installed_file(&directory, &file.path)?;
            total += bytes.len() as u64;
            if total > MAX_PACKAGE_BYTES {
                return Err(PackageError::Malformed(
                    "package の展開後の大きさが上限を超えています".to_owned(),
                ));
            }
            files.insert(file.path.clone(), bytes);
        }
        verify_files(&manifest, &files)?;
        // parse_manifest は key_id が存在すれば必ず署名を検証する。
        let signature_verified = serde_json::from_slice::<Value>(&raw)
            .map_err(|error| PackageError::Malformed(error.to_string()))?
            .get("key_id")
            .is_some();
        Ok(VerifiedPackage {
            verified_id: manifest.id.clone(),
            verified_capabilities: manifest.capabilities.clone(),
            manifest,
            files,
            manifest_digest: format!("{:x}", Sha256::digest(&raw)),
            signature_verified,
        })
    }

    /// package を検証して導入し、目録へ宣言を登録する。
    ///
    /// `enabled` は登録する宣言の有効状態であり、反映は入口の再起動で行う。同じ package の
    /// 再導入は同じ宣言の再登録になるため、目録の file を書き換えない。
    pub fn install(
        &self,
        catalog: &mut ExtensionCatalog,
        package: &Path,
        enabled: bool,
    ) -> Result<InstallOutcome, PackageError> {
        self.install_inner(catalog, package, enabled, InstallPolicy::Explicit)
            .map(|outcome| outcome.expect("通常の導入は必ず結果を返す"))
    }

    /// 同梱の初回導入。削除済みを含む既存の目録を上書きしない。
    pub fn install_if_missing(
        &self,
        catalog: &mut ExtensionCatalog,
        package: &Path,
        enabled: bool,
    ) -> Result<Option<InstallOutcome>, PackageError> {
        self.install_inner(catalog, package, enabled, InstallPolicy::Missing)
    }

    /// 同梱物の初回導入、または同じ署名者による新しい SemVer への更新。
    /// 削除済みを復元せず、導入済み拡張の有効状態を引き継ぐ。
    pub fn install_or_upgrade_bundled(
        &self,
        catalog: &mut ExtensionCatalog,
        package: &Path,
        enabled: bool,
    ) -> Result<Option<InstallOutcome>, PackageError> {
        self.install_inner(catalog, package, enabled, InstallPolicy::BundledUpgrade)
    }

    /// 開発時のみ、同じ署名者による同一版の変更も再導入する。
    pub fn refresh_development_bundled(
        &self,
        catalog: &mut ExtensionCatalog,
        package: &Path,
        enabled: bool,
    ) -> Result<Option<InstallOutcome>, PackageError> {
        self.install_inner(catalog, package, enabled, InstallPolicy::DevelopmentRefresh)
    }

    fn install_inner(
        &self,
        catalog: &mut ExtensionCatalog,
        package: &Path,
        mut enabled: bool,
        policy: InstallPolicy,
    ) -> Result<Option<InstallOutcome>, PackageError> {
        let archive = read_archive(package)?;
        let manifest_value = archive
            .get(MANIFEST_NAME)
            .ok_or_else(|| PackageError::Malformed(format!("{MANIFEST_NAME} がない")))?;
        let manifest = parse_manifest(manifest_value, &self.keys, self.allow_unsigned_development)?;
        if matches!(policy, InstallPolicy::DevelopmentRefresh)
            && serde_json::from_slice::<Value>(manifest_value)
                .map_err(|error| PackageError::Malformed(error.to_string()))?
                .get("key_id")
                .is_none()
        {
            return Err(PackageError::Malformed(
                "開発用同梱物には署名が必要です".into(),
            ));
        }
        if manifest.kind != PackageKind::Extension {
            return Err(PackageError::NotAnExtension(manifest.kind));
        }
        verify_files(&manifest, &archive)?;

        let _lock = lock_install(catalog.root())?;
        // 前回の中断を先に回復する。目録と実体が食い違ったまま判断しない。
        // lock は取得済みなので、入れ子にせず `recover_locked` を呼ぶ。
        crate::journal::recover_locked(catalog)?;
        // 別の入口が同じ目録を変えている可能性がある。判断の前に file を正本にする。
        catalog.reload()?;
        if let Some(entry) = catalog.get(&manifest.id) {
            match policy {
                InstallPolicy::Explicit => {}
                InstallPolicy::Missing => return Ok(None),
                InstallPolicy::BundledUpgrade | InstallPolicy::DevelopmentRefresh => {
                    if !entry.state.is_installed() {
                        return Ok(None);
                    }
                    let (Ok(old), Ok(new)) = (
                        semver::Version::parse(entry.version.as_str()),
                        semver::Version::parse(manifest.version.as_str()),
                    ) else {
                        return Ok(None);
                    };
                    let order = old.cmp_precedence(&new);
                    if order.is_gt()
                        || (order.is_eq() && matches!(policy, InstallPolicy::BundledUpgrade))
                    {
                        return Ok(None);
                    }
                    let directory = catalog.installed_directory(&manifest.id)?;
                    let old_raw = match read_installed_file(&directory, MANIFEST_NAME) {
                        Ok(raw) => raw,
                        Err(PackageError::Io(error)) if error.kind() == io::ErrorKind::NotFound => {
                            return Ok(None);
                        }
                        Err(error) => return Err(error),
                    };
                    let old_value: Value = serde_json::from_slice(&old_raw)
                        .map_err(|error| PackageError::Malformed(error.to_string()))?;
                    let new_value: Value = serde_json::from_slice(manifest_value)
                        .map_err(|error| PackageError::Malformed(error.to_string()))?;
                    let old_key = old_value.get("key_id").and_then(Value::as_str);
                    let new_key = new_value.get("key_id").and_then(Value::as_str);
                    if old_key.is_none() || old_key != new_key {
                        return Ok(None);
                    }
                    let old_manifest = parse_manifest(&old_raw, &self.keys, false)?;
                    if old_manifest.id != manifest.id || old_manifest.version != entry.version {
                        return Err(PackageError::Malformed(
                            "目録と導入済み manifest が一致しません".into(),
                        ));
                    }
                    if order.is_eq() && old_raw == *manifest_value {
                        return Ok(None);
                    }
                    enabled = entry.state.is_enabled();
                }
            }
        }
        // manifest が `bundled` を宣言しても、同梱経路の登録でだけ目録へ写す。
        let bundled = manifest.bundled && policy.is_bundled();
        match self.contracts.check(&manifest.requires) {
            Ok(()) => {
                // 展開先の実体を先に用意し、目録を書けたときだけ置き換える。目録を
                // 書けない場合に新しい実体だけを残すと「package が入っている」と誤認
                // させるため、置き換えは目録の書き込み後に行う。
                let previous = catalog.get(&manifest.id).cloned();
                let staged = stage(catalog, &manifest, &archive)?;
                // ここから先で終了しても、次の起動が journal を見て段階に応じて回復する。
                // 記録は「前の宣言」であり、取り消すときに戻す値になる。
                if let Err(error) = crate::journal::begin(
                    catalog.root(),
                    &manifest.id,
                    PendingOperation::Install,
                    previous.clone(),
                ) {
                    let _ = fs::remove_dir_all(&staged);
                    return Err(PackageError::Catalog(error));
                }
                let result = (|| -> Result<(), PackageError> {
                    catalog.register(
                        ExtensionEntry::new(
                            manifest.id.clone(),
                            manifest.version.clone(),
                            ExtensionState::installed(enabled),
                        )
                        .with_bundled(bundled),
                    )?;
                    crate::journal::advance(
                        catalog.root(),
                        &manifest.id,
                        PendingPhase::CatalogWritten,
                    )?;
                    // 退避まで進めたら段階を記録し、その後で新しい実体を置く。
                    // 退避したまま落ちても、回復が旧版を戻せるようにするため。
                    backup(catalog, &manifest.id)?;
                    crate::journal::advance(catalog.root(), &manifest.id, PendingPhase::BackedUp)?;
                    place(catalog, &manifest.id, &staged)?;
                    crate::journal::advance(catalog.root(), &manifest.id, PendingPhase::Swapped)?;
                    Ok(())
                })();
                match result {
                    Ok(()) => {
                        // 確定後に退避した旧版を片付ける。失敗しても実体は新しく、
                        // 次の回復が `.swap` を掃除する。
                        if let Err(error) =
                            remove_directory(&swap_path(catalog.root(), &manifest.id))
                        {
                            eprintln!("拡張 {} の退避した旧版を消せません: {error}", manifest.id);
                        }
                        crate::journal::finish(catalog.root(), &manifest.id)?;
                        Ok(Some(InstallOutcome::Installed {
                            id: manifest.id,
                            version: manifest.version,
                            enabled,
                        }))
                    }
                    Err(error) => {
                        // 実体を置き換えられなかった。今の段階から回復して、目録と実体を
                        // 操作前へ戻す。回復できなければ、目録を宣言として配ってはいけない
                        // 状態であることを呼び出し側へ伝える。
                        let _ = fs::remove_dir_all(&staged);
                        match crate::journal::recover_locked(catalog) {
                            Ok(_) => Err(error),
                            Err(recovery) => Err(PackageError::Unrecovered {
                                cause: error.to_string(),
                                recovery: recovery.to_string(),
                            }),
                        }
                    }
                }
            }
            Err(reason) => {
                // 導入済みの版が動いているなら、その宣言と実体を残す。非互換の版を
                // 入れようとしたために、動いている版を失わせない。
                let previous = catalog
                    .get(&manifest.id)
                    .filter(|entry| entry.state.is_installed())
                    .cloned();
                let kept_previous = previous.is_some();
                if previous.is_none() {
                    // 目録を先に「非互換」へ変え、その後に旧版の実体を消す。順序を逆に
                    // すると、目録を書けなかったときに「導入済みなのに実体が無い」状態を
                    // 残す。拡張データは再導入で引き継げるよう消さない。
                    catalog.register(
                        ExtensionEntry::new(
                            manifest.id.clone(),
                            manifest.version.clone(),
                            ExtensionState::incompatible(),
                        )
                        .with_bundled(bundled),
                    )?;
                    remove_directory(&catalog.installed_directory(&manifest.id)?)?;
                }
                Ok(Some(InstallOutcome::Incompatible {
                    id: manifest.id,
                    version: manifest.version,
                    reason,
                    kept_previous,
                }))
            }
        }
    }

    /// 有効化・無効化を目録の宣言として登録する。
    ///
    /// 反映は入口の再起動で行う。未導入・非互換の拡張と、目録に無い ID は `None`。
    pub fn set_enabled(
        &self,
        catalog: &mut ExtensionCatalog,
        id: &ExtensionPackageId,
        enabled: bool,
    ) -> Result<Option<Registration>, PackageError> {
        let _lock = lock_install(catalog.root())?;
        Ok(catalog.set_enabled(id, enabled)?)
    }

    /// 導入済み package を取り除き、宣言を「未導入」にする。
    ///
    /// 拡張データ（`data/<id>/`）は消さない。再導入した拡張が同じデータを引き継ぐ。
    ///
    /// 実体は先に退避し、目録の更新が成功してから消す。目録を書けなかったときに
    /// 実体だけを失わないため。
    ///
    /// 目録で `bundled` の拡張は [`PackageError::Bundled`]（code: [`BUNDLED_EXTENSION`]）で
    /// 拒否する（#463）。承認の取り消し・実体の退避・journal の記録のどれも行わず、
    /// 目録を変えないまま拒否する。有効化・無効化（[`ExtensionLoader::set_enabled`]）は
    /// 同梱拡張にも許す（取り外しではなく状態の切り替えのため）。
    pub fn remove(
        &self,
        catalog: &mut ExtensionCatalog,
        id: &ExtensionPackageId,
    ) -> Result<(), PackageError> {
        let _lock = lock_install(catalog.root())?;
        // 前回の中断を先に回復する。目録と実体が食い違ったまま判断しない。
        // lock は取得済みなので、入れ子にせず `recover_locked` を呼ぶ。
        crate::journal::recover_locked(catalog)?;
        // 別の入口が同じ目録を変えている可能性がある。判断の前に file を正本にする。
        catalog.reload()?;
        let entry = catalog
            .get(id)
            .cloned()
            .ok_or_else(|| PackageError::Malformed(format!("目録に {id} がない")))?;
        // 同梱拡張は取り外せない（#463）。以降のどの変更も行わないよう、最初に拒否する。
        if entry.bundled {
            return Err(PackageError::Bundled(id.clone()));
        }
        // 除去が途中で失敗しても承認は取り消したままにする（安全側に倒す）。
        crate::CapabilityApprovals::new(catalog.root().to_owned())
            .revoke_extension(id)
            .map_err(PackageError::Io)?;
        // 退避より先に記録する。退避したまま落ちても回復が実体を戻せるようにするため。
        crate::journal::begin(
            catalog.root(),
            id,
            PendingOperation::Remove,
            Some(entry.clone()),
        )?;
        let result = (|| -> Result<(), PackageError> {
            backup_removal(catalog, id)?;
            crate::journal::advance(catalog.root(), id, PendingPhase::BackedUp)?;
            catalog.register(
                ExtensionEntry::new(
                    entry.id.clone(),
                    entry.version,
                    ExtensionState::unavailable(),
                )
                .with_bundled(entry.bundled),
            )?;
            crate::journal::advance(catalog.root(), id, PendingPhase::Swapped)?;
            Ok(())
        })();
        match result {
            Ok(()) => {
                remove_directory(&swap_path(catalog.root(), id))?;
                crate::journal::finish(catalog.root(), id)?;
                Ok(())
            }
            Err(error) => {
                // 導入と同じ回復経路に委ねる。段階に応じて実体と宣言を操作前へ戻す。
                // 回復できなければ、目録を配ってはいけない状態であることを伝える。
                match crate::journal::recover_locked(catalog) {
                    Ok(_) => Err(error),
                    Err(recovery) => Err(PackageError::Unrecovered {
                        cause: error.to_string(),
                        recovery: recovery.to_string(),
                    }),
                }
            }
        }
    }
}
