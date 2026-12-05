use super::*;

impl HostExtensions {
    /// 目録を開く。Host の起動は妨げない。
    ///
    /// 壊れた目録を空として扱うと、導入済み拡張の宣言を失う。上書きもしないため、
    /// 読めない間は宣言の要求にエラーを返し、file はそのまま残す。
    pub(crate) fn load(directory: Option<&std::path::Path>) -> Self {
        Self::load_with_development(directory, false)
    }

    pub(crate) fn load_with_development(
        directory: Option<&std::path::Path>,
        development: bool,
    ) -> Self {
        // 実行可能な worker の handshake を確認した場合にだけ、その実行契約を提供する。
        // 開発モードでは環境変数 LAPIS_DEV_EXTENSION_HOST で worker の実行ファイルを
        // 指定できる（cargo test の実行ファイルとなりディレクトリが異なる環境用。
        // 本番モードでは現在の実行ファイルと同じディレクトリだけを見る）。
        let worker = directory
            .and_then(|_| {
                if development && let Some(path) = std::env::var_os("LAPIS_DEV_EXTENSION_HOST") {
                    return Some(std::path::PathBuf::from(path));
                }
                std::env::current_exe().ok().and_then(|exe| {
                    exe.parent().map(|parent| {
                        parent.join(format!(
                            "lapis-extension-host{}",
                            std::env::consts::EXE_SUFFIX
                        ))
                    })
                })
            })
            .filter(|path| path.is_file())
            .and_then(|path| {
                host_extension_runtime::supervisor::probe_worker(&path)
                    .ok()
                    .map(|capabilities| (path, capabilities))
            });
        let supports_dispatch = worker.as_ref().is_some_and(|(_, capabilities)| {
            capabilities.dispatch_version.as_deref()
                == Some(host_extension_runtime::DISPATCH_VERSION)
        });
        let supports_native = cfg!(all(windows, target_arch = "x86_64"))
            && worker.as_ref().is_some_and(|(_, capabilities)| {
                capabilities.native_version.as_deref()
                    == Some(host_extension_runtime::NATIVE_ABI_VERSION)
            });
        #[cfg(windows)]
        let supports_pty = worker.as_ref().is_some_and(|(_, capabilities)| {
            capabilities.pty_version.as_deref() == Some(host_extension_runtime::PTY_VERSION)
        });
        #[cfg(windows)]
        let supports_process_info = supports_pty
            && worker.as_ref().is_some_and(|(_, capabilities)| {
                capabilities.process_info_version.as_deref()
                    == Some(host_extension_runtime::PROCESS_INFO_VERSION)
            });
        let worker_executable = worker.map(|(path, _)| path);
        let mut contracts = HostContracts::current();
        contracts.add_version(
            ContractId::try_new(protocol_types::extension_ui::STATIC_CONTRIBUTIONS_CONTRACT)
                .expect("valid contract id"),
            semver::Version::parse(protocol_types::extension_ui::STATIC_CONTRIBUTIONS_VERSION)
                .expect("valid contract version"),
        );
        contracts.add_version(
            ContractId::try_new(protocol_types::extension_ui::STATIC_VIEWS_CONTRACT)
                .expect("valid contract id"),
            semver::Version::parse(protocol_types::extension_ui::STATIC_VIEWS_VERSION)
                .expect("valid contract version"),
        );
        contracts.add_version(
            ContractId::try_new(protocol_types::extension_ui::STATIC_CHROME_CONTRACT)
                .expect("valid contract id"),
            semver::Version::parse(protocol_types::extension_ui::STATIC_CHROME_VERSION)
                .expect("valid contract version"),
        );
        // path 解決は Host が拡張へ dispatch する。worker の有無に関わらず Host が提供する。
        contracts.add_version(
            ContractId::try_new(protocol_types::extension_paths::CONTRACT)
                .expect("valid contract id"),
            semver::Version::parse(protocol_types::extension_paths::VERSION)
                .expect("valid contract version"),
        );
        if worker_executable.is_some() {
            if supports_native {
                contracts.add_version(
                    ContractId::try_new(host_extension_runtime::NATIVE_ABI_CONTRACT)
                        .expect("valid contract id"),
                    semver::Version::parse(host_extension_runtime::NATIVE_ABI_VERSION)
                        .expect("valid contract version"),
                );
            }
            contracts.add_version(
                ContractId::try_new(host_extension_runtime::LIFECYCLE_CONTRACT)
                    .expect("valid contract id"),
                semver::Version::parse(host_extension_runtime::LIFECYCLE_VERSION)
                    .expect("valid contract version"),
            );
            if supports_dispatch {
                contracts.add_version(
                    ContractId::try_new(host_extension_runtime::DISPATCH_CONTRACT)
                        .expect("valid contract id"),
                    semver::Version::parse(host_extension_runtime::DISPATCH_VERSION)
                        .expect("valid contract version"),
                );
            }
            #[cfg(windows)]
            if supports_pty {
                contracts.add_version(
                    ContractId::try_new("snowfairy.process.pty").expect("valid contract id"),
                    semver::Version::new(1, 0, 0),
                );
            }
            #[cfg(windows)]
            if supports_process_info {
                contracts.add_version(
                    ContractId::try_new(host_extension_runtime::PROCESS_INFO_CONTRACT)
                        .expect("valid contract id"),
                    semver::Version::parse(host_extension_runtime::PROCESS_INFO_VERSION)
                        .expect("valid contract version"),
                );
            }
        }
        let loader = match trusted_keys(directory).map(|keys| {
            let loader = ExtensionLoader::new(keys, contracts);
            if development {
                loader.allow_unsigned_local_development()
            } else {
                loader
            }
        }) {
            Ok(loader) => Loader::Ready(loader),
            Err(error) => {
                let message = error.to_string();
                eprintln!("拡張の署名鍵を読めないため、package を読み込めません: {message}");
                Loader::Unavailable(message)
            }
        };
        let Some(directory) = directory else {
            return Self {
                catalog: Catalog::Absent,
                loader,
                worker_executable,
                inconsistent: Mutex::new(None),
                runtime_packages: Mutex::new(std::collections::BTreeMap::new()),
                permissions_directory: None,
                #[cfg(windows)]
                supports_pty,
            };
        };
        let catalog = match ExtensionCatalog::open(directory.join("extensions")) {
            Ok(catalog) => Catalog::Ready(Mutex::new(catalog)),
            Err(error) => {
                let message = error.to_string();
                eprintln!("拡張の目録を読めません: {message}");
                Catalog::Unreadable(message)
            }
        };
        let mut inconsistent = None;
        let catalog = match catalog {
            Catalog::Ready(catalog) => {
                // 前回の導入・除去が中断していれば、目録を公開する前に完了／取り消しする。
                // 実体の無い「導入済み」を宣言として配らないため、回復に失敗した場合は
                // 目録を公開しない（file は残し、次の起動で再試行する）。
                let recovered = {
                    let mut guard = catalog
                        .lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner());
                    host_extensions_entry::recover_pending_installs(&mut guard)
                };
                match recovered {
                    Ok(_) => Catalog::Ready(catalog),
                    Err(error) => {
                        let message = format!("中断した拡張の導入を回復できません: {error}");
                        eprintln!("{message}");
                        inconsistent = Some(message.clone());
                        Catalog::Unreadable(message)
                    }
                }
            }
            other => other,
        };
        Self {
            catalog,
            loader,
            worker_executable,
            inconsistent: Mutex::new(inconsistent),
            runtime_packages: Mutex::new(std::collections::BTreeMap::new()),
            permissions_directory: Some(directory.join("extensions")),
            #[cfg(windows)]
            supports_pty,
        }
    }
}
