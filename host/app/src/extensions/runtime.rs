use super::*;

impl HostExtensions {
    pub(crate) fn worker_executable(&self) -> Option<&std::path::Path> {
        self.worker_executable.as_deref()
    }

    /// インストール後の変更ではなく、現在実行中の署名済み manifest を参照する。
    pub(crate) fn declares_dispatch(&self, id: &str) -> Result<bool, String> {
        let packages = self
            .runtime_packages
            .lock()
            .map_err(|error| error.to_string())?;
        let package = packages.get(id).ok_or("拡張が実行されていません")?;
        let version = semver::Version::parse(host_extension_runtime::DISPATCH_VERSION)
            .expect("valid contract version");
        Ok(package.manifest.requires.iter().any(|requirement| {
            requirement.contract.as_str() == host_extension_runtime::DISPATCH_CONTRACT
                && requirement.minimum.cmp_precedence(&version).is_le()
                && requirement.maximum.cmp_precedence(&version).is_ge()
        }))
    }

    /// 起動時に検証した package から、path 解決の契約を宣言した拡張を返す。
    pub(crate) fn path_extensions(&self) -> Result<crate::extension_paths::PathExtensions, String> {
        let packages = self
            .runtime_packages
            .lock()
            .map_err(|error| error.to_string())?;
        Ok(crate::extension_paths::path_extensions(&packages))
    }

    /// 実行中の package が宣言した dispatch の能力対応を返す。
    pub(crate) fn dispatch_policy(
        &self,
        id: &str,
    ) -> Result<Option<host_extensions_entry::PackageDispatchPolicy>, String> {
        let packages = self
            .runtime_packages
            .lock()
            .map_err(|error| error.to_string())?;
        let package = packages.get(id).ok_or("拡張が実行されていません")?;
        Ok(package.manifest.dispatch.clone())
    }

    /// 操作が必要とする能力。Host は操作名を持たず、宣言だけを読む。
    pub(crate) fn required_capability(
        &self,
        request: &protocol_wire::HostExtensionDispatchRequest,
    ) -> Result<Option<String>, String> {
        let policy = self.dispatch_policy(&request.id)?;
        Ok(policy.and_then(|policy| {
            crate::dispatch_policy::required_capability(
                &policy,
                &request.operation,
                &request.payload,
            )
        }))
    }

    /// 実行前に Host が使用中を確認する resource の ID。宣言が無ければ `None`。
    /// 呼び出し元 Session に `host.manage` まで要求する操作か。
    pub(crate) fn requires_manage(&self, id: &str, operation: &str) -> Result<bool, String> {
        let policy = self.dispatch_policy(id)?;
        Ok(
            policy
                .is_some_and(|policy| crate::dispatch_policy::requires_manage(&policy, operation)),
        )
    }

    pub(crate) fn resource_id(
        &self,
        id: &str,
        operation: &str,
        payload: &str,
    ) -> Result<Option<String>, String> {
        let policy = self.dispatch_policy(id)?;
        Ok(policy
            .and_then(|policy| crate::dispatch_policy::resource_id(&policy, operation, payload)))
    }

    /// 拡張 dispatch 操作の能力承認を照合する。既定では一切承認しない。
    ///
    /// 承認は package が宣言した版に結び付く。Host が `1.0.0` を仮定すると、
    /// 宣言版が異なる package は承認しても dispatch が通らなくなる。
    pub(crate) fn operation_capability_granted(
        &self,
        id: &str,
        capability: &str,
    ) -> Result<bool, String> {
        let version = {
            let packages = self
                .runtime_packages
                .lock()
                .map_err(|error| error.to_string())?;
            let package = packages.get(id).ok_or("実行中の拡張がありません")?;
            package
                .manifest
                .capabilities
                .iter()
                .find(|declared| declared.id.as_str() == capability)
                .map(|declared| declared.version.clone())
                .ok_or("宣言されていない能力です")?
        };
        let capability = host_extensions_entry::PackageCapability {
            id: ContractId::try_new(capability).map_err(|error| error.to_string())?,
            version,
        };
        self.capability_granted(id, &capability)
    }

    /// 起動時に検証した package の能力承認を毎回照合する。既定では一切承認しない。
    pub(crate) fn capability_granted(
        &self,
        id: &str,
        capability: &host_extensions_entry::PackageCapability,
    ) -> Result<bool, String> {
        let packages = self
            .runtime_packages
            .lock()
            .map_err(|error| error.to_string())?;
        let package = packages.get(id).ok_or("実行中の拡張がありません")?;
        let directory = self
            .permissions_directory
            .as_ref()
            .ok_or("拡張の状態ディレクトリがありません")?;
        host_extensions_entry::CapabilityApprovals::new(directory.clone())
            .is_granted(package, capability)
            .map_err(|error| error.to_string())
    }

    /// 起動時に検証した package の能力承認を毎回照合する。
    #[cfg(windows)]
    pub(crate) fn pty_approved(&self, id: &str) -> Result<bool, String> {
        let declares_pty = {
            let packages = self
                .runtime_packages
                .lock()
                .map_err(|error| error.to_string())?;
            let package = packages.get(id).ok_or("実行中の拡張がありません")?;
            declares_pty_contract(package)
        };
        if !declares_pty {
            return Ok(false);
        }
        let capability = host_extensions_entry::PackageCapability {
            id: ContractId::try_new("process.pty").expect("valid capability"),
            version: semver::Version::new(1, 0, 0),
        };
        self.capability_granted(id, &capability)
    }

    #[cfg(windows)]
    pub(crate) fn process_info_declared(&self, id: &str) -> Result<bool, String> {
        let packages = self
            .runtime_packages
            .lock()
            .map_err(|error| error.to_string())?;
        let package = packages.get(id).ok_or("実行中の拡張がありません")?;
        let version = semver::Version::parse(host_extension_runtime::PROCESS_INFO_VERSION)
            .expect("valid contract version");
        Ok(package.manifest.requires.iter().any(|requirement| {
            requirement.contract.as_str() == host_extension_runtime::PROCESS_INFO_CONTRACT
                && requirement.minimum.cmp_precedence(&version).is_le()
                && requirement.maximum.cmp_precedence(&version).is_ge()
        }))
    }

    /// 検証済みの導入 package が宣言した能力だけを承認・取消する。
    /// 能力の宣言と承認は別で、未承認が既定。package が変われば再承認が必要。
    pub(crate) fn set_capability_approval(
        &self,
        id: &str,
        capability: &str,
        version: &str,
        granted: bool,
        expected_digest: &str,
    ) -> Result<(), String> {
        let id = ExtensionPackageId::try_new(id).map_err(|error| error.to_string())?;
        let capability_id = ContractId::try_new(capability).map_err(|error| error.to_string())?;
        let version = semver::Version::parse(version).map_err(|error| error.to_string())?;
        if !granted {
            return self.revoke_capability(&id, &capability_id);
        }
        let loader = self.loader()?;
        let mut catalog = self.catalog_mut()?;
        let package = loader
            .load_installed(&mut catalog, &id)
            .map_err(|error| error.to_string())?;
        if package.manifest_digest() != expected_digest {
            return Err("Extension changed; review permissions again".into());
        }
        let capability = host_extensions_entry::PackageCapability {
            id: capability_id,
            version,
        };
        // 宣言されていない能力は承認できない（manifest の capabilities が正本）。
        if !package
            .manifest
            .capabilities
            .iter()
            .any(|declared| declared.id == capability.id && declared.version == capability.version)
        {
            return Err("宣言されていない能力です".into());
        }
        host_extensions_entry::CapabilityApprovals::new(catalog.root().to_owned())
            .set(&package, &capability, granted)
            .map_err(|error| error.to_string())
    }

    /// 検証済みの導入 package が宣言した能力だけを承認・取消する。
    #[cfg(windows)]
    pub(crate) fn set_pty_approval(
        &self,
        id: &str,
        granted: bool,
        expected_digest: &str,
    ) -> Result<(), String> {
        let id = ExtensionPackageId::try_new(id).map_err(|error| error.to_string())?;
        // 取消は package を読めなくてもできるため先に実行する（従来どおり）。
        if !granted {
            return self.revoke_capability(
                &id,
                &ContractId::try_new("process.pty").expect("valid capability"),
            );
        }
        let loader = self.loader()?;
        let mut catalog = self.catalog_mut()?;
        let package = loader
            .load_installed(&mut catalog, &id)
            .map_err(|error| error.to_string())?;
        if !declares_pty_contract(&package) {
            return Err("PTY v1 契約が宣言されていません".into());
        }
        drop(catalog);
        self.set_capability_approval(
            id.as_str(),
            "process.pty",
            "1.0.0",
            granted,
            expected_digest,
        )
    }

    pub(crate) fn revoke_capability(
        &self,
        id: &ExtensionPackageId,
        capability: &ContractId,
    ) -> Result<(), String> {
        let directory = self
            .permissions_directory
            .as_ref()
            .ok_or("拡張の状態ディレクトリがありません")?;
        host_extensions_entry::CapabilityApprovals::new(directory.clone())
            .revoke_capability(id, capability)
            .map_err(|error| error.to_string())
    }

    #[cfg(windows)]
    pub(crate) fn runtime_ids(&self) -> Vec<String> {
        self.runtime_packages
            .lock()
            .map(|packages| packages.keys().cloned().collect())
            .unwrap_or_default()
    }
}
