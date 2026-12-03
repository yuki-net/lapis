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

    /// 起動時に検証した package から Git 拡張の identity を返す。
    /// worktree の path 解決には `snowfairy.git` を使い、イベント redaction は宣言した
    /// 全 package を対象にする。
    pub(crate) fn git_extensions(
        &self,
    ) -> Result<crate::extensions_identity::GitExtensions, String> {
        let packages = self
            .runtime_packages
            .lock()
            .map_err(|error| error.to_string())?;
        Ok(crate::extensions_identity::git_extensions(&packages))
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
