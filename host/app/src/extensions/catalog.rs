use super::*;

impl HostExtensions {
    pub(crate) fn capabilities(
        &self,
        id: &str,
    ) -> Result<protocol_wire::HostExtensionCapabilitiesResponse, String> {
        let id = ExtensionPackageId::try_new(id).map_err(|error| error.to_string())?;
        let loader = self.loader()?;
        let mut catalog = self.catalog_mut()?;
        let package = loader
            .inspect_installed(&mut catalog, &id)
            .map_err(|error| error.to_string())?;
        let approvals = host_extensions_entry::CapabilityApprovals::new(catalog.root().to_owned());
        #[cfg(windows)]
        let pty_supported = self.supports_pty;
        #[cfg(not(windows))]
        let pty_supported = false;
        let mut capabilities = Vec::new();
        for capability in &package.manifest.capabilities {
            // この Host が実際に強制する能力だけ supported にする。宣言されただけの
            // 未知の能力を承認 UI に出さない。process.pty は版と契約、git は Host が
            // dispatch で照合するため package の宣言版をそのまま使う。
            let supported = match capability.id.as_str() {
                "process.pty" => {
                    pty_supported
                        && loader.is_compatible(&package)
                        && capability.version == semver::Version::new(1, 0, 0)
                        && declares_pty_contract(&package)
                }
                // dispatch の宣言が参照する能力は、Host が操作ごとに照合する。
                id if package
                    .manifest
                    .dispatch
                    .as_ref()
                    .is_some_and(|policy| declares_capability(policy, id)) =>
                {
                    loader.is_compatible(&package)
                }
                _ => false,
            };
            capabilities.push(protocol_wire::HostExtensionCapability {
                id: capability.id.as_str().to_owned(),
                version: capability.version.to_string(),
                approved: approvals
                    .is_granted(&package, capability)
                    .map_err(|error| error.to_string())?,
                supported,
            });
        }
        Ok(protocol_wire::HostExtensionCapabilitiesResponse {
            id: id.as_str().to_owned(),
            manifest_digest: package.manifest_digest().to_owned(),
            capabilities,
        })
    }

    /// 現在の目録を宣言として返す。
    pub(crate) fn list(&self) -> Result<HostExtensionsListResponse, String> {
        // 目録と実体が食い違ったままなら、宣言を配らない。
        if let Some(reason) = self.inconsistent() {
            return Err(reason);
        }
        let catalog = match &self.catalog {
            Catalog::Absent => return Ok(HostExtensionsListResponse::default()),
            Catalog::Ready(catalog) => catalog,
            Catalog::Unreadable(message) => return Err(message.clone()),
        };
        let catalog = catalog
            .lock()
            .map_err(|_| "拡張の目録を取得できません".to_owned())?;
        // 宣言の集約は crate の `ExtensionDeclarations` を正本にし、Host 側で写しを
        // 二重に作らない。
        let declarations = ExtensionDeclarations::from_catalog(&catalog);
        Ok(HostExtensionsListResponse {
            extensions: declarations
                .extensions
                .iter()
                .map(|declaration| HostExtension {
                    id: declaration.id.clone(),
                    version: declaration.version.clone(),
                    installed: declaration.installed,
                    enabled: declaration.enabled,
                    active: None,
                    incompatible: declaration.incompatible,
                    bundled: declaration.bundled,
                })
                .collect(),
            contributions: Vec::new(),
        })
    }

    /// `.snowfairy` package を読み込み、目録へ宣言を登録する。
    pub(crate) fn install(
        &self,
        package: &std::path::Path,
        enabled: bool,
    ) -> Result<InstallOutcome, String> {
        let loader = self.loader()?;
        let mut catalog = self.catalog_mut()?;
        match loader.install(&mut catalog, package, enabled) {
            Ok(outcome) => Ok(outcome),
            Err(error) => {
                self.record_recovery_failure(&error);
                Err(error.to_string())
            }
        }
    }

    /// 有効化・無効化を目録の宣言として登録する。`None` は変更できない対象。
    pub(crate) fn set_enabled(
        &self,
        id: &str,
        enabled: bool,
    ) -> Result<Option<Registration>, String> {
        let id = ExtensionPackageId::try_new(id).map_err(|error| error.to_string())?;
        let loader = self.loader()?;
        let mut catalog = self.catalog_mut()?;
        loader
            .set_enabled(&mut catalog, &id, enabled)
            .map_err(|error| error.to_string())
    }

    /// 導入済み package を取り除く。拡張データは残す。
    ///
    /// 同梱拡張（`bundled`）は入口（extensions-entry）側で `BUNDLED_EXTENSION` として
    /// 拒否され、この error 文字列にもその code が含まれる（#463）。
    pub(crate) fn remove(&self, id: &str) -> Result<(), String> {
        let id = ExtensionPackageId::try_new(id).map_err(|error| error.to_string())?;
        let loader = self.loader()?;
        let mut catalog = self.catalog_mut()?;
        match loader.remove(&mut catalog, &id) {
            Ok(()) => Ok(()),
            Err(error) => {
                self.record_recovery_failure(&error);
                Err(error.to_string())
            }
        }
    }

    pub(super) fn catalog_mut(
        &self,
    ) -> Result<std::sync::MutexGuard<'_, ExtensionCatalog>, String> {
        match &self.catalog {
            Catalog::Absent => Err("この Host は拡張の状態ディレクトリを持ちません".to_owned()),
            Catalog::Ready(catalog) => catalog
                .lock()
                .map_err(|_| "拡張の目録を取得できません".to_owned()),
            Catalog::Unreadable(message) => Err(message.clone()),
        }
    }

    pub(super) fn loader(&self) -> Result<&ExtensionLoader, String> {
        match &self.loader {
            Loader::Ready(loader) => Ok(loader),
            Loader::Unavailable(message) => Err(message.clone()),
        }
    }

    fn inconsistent(&self) -> Option<String> {
        self.inconsistent
            .lock()
            .ok()
            .and_then(|reason| reason.clone())
    }

    /// 回復に失敗した操作を記録し、以後の宣言公開を止める。
    ///
    /// 次に起動して回復が成功するまで、実体と宣言が食い違ったままである。
    pub(super) fn record_recovery_failure(&self, error: &host_extensions_entry::PackageError) {
        if error.leaves_inconsistent_state()
            && let Ok(mut reason) = self.inconsistent.lock()
        {
            *reason = Some(error.to_string());
        }
    }
}

/// dispatch の宣言が参照する能力か。
fn declares_capability(policy: &host_extensions_entry::PackageDispatchPolicy, id: &str) -> bool {
    policy
        .operations
        .values()
        .any(|capability| capability == id)
        || policy
            .payload_capabilities
            .iter()
            .any(|rule| rule.capability == id)
        || policy.default.as_deref() == Some(id)
}
