use super::*;

impl HostExtensions {
    /// 無効化などの目録変更は次の Host 起動までこのスナップショットへ影響しない。
    /// 起動時に有効な package の署名と内容を再検証し、その bytes を固定する。
    pub(crate) fn startup_components(&self) -> StartupExtensions {
        if let Ok(mut packages) = self.runtime_packages.lock() {
            packages.clear();
        }
        let mut failures = std::collections::BTreeMap::new();
        let loader = match self.loader() {
            Ok(loader) => loader,
            Err(error) => {
                failures.insert("host".to_owned(), error);
                return (
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    failures,
                    Vec::new(),
                );
            }
        };
        let mut catalog = match &self.catalog {
            Catalog::Absent => {
                return (
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    failures,
                    Vec::new(),
                );
            }
            Catalog::Unreadable(error) => {
                failures.insert("host".to_owned(), error.clone());
                return (
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    Vec::new(),
                    failures,
                    Vec::new(),
                );
            }
            Catalog::Ready(catalog) => match catalog.lock() {
                Ok(catalog) => catalog,
                Err(_) => {
                    failures.insert("host".to_owned(), "拡張の目録を取得できません".to_owned());
                    return (
                        Vec::new(),
                        Vec::new(),
                        Vec::new(),
                        Vec::new(),
                        failures,
                        Vec::new(),
                    );
                }
            },
        };
        let ids: Vec<_> = catalog
            .entries()
            .filter(|entry| entry.state.is_installed() && entry.state.is_enabled())
            .map(|entry| entry.id.clone())
            .collect();
        let mut components = Vec::new();
        let mut native_components = Vec::new();
        let mut contributions = Vec::new();
        let mut data_active = Vec::new();
        let mut runtime_ids = Vec::new();
        let mut total_declaration_bytes = 0usize;
        for id in ids {
            match loader.load_installed(&mut catalog, &id) {
                Ok(mut package) => {
                    let requires_runtime = package.manifest.requires.iter().any(|requirement| {
                        requirement.contract.as_str() == host_extension_runtime::LIFECYCLE_CONTRACT
                    });
                    let view_bytes = package.files.remove("views.json");
                    let views_declared = package.manifest.requires.iter().any(|requirement| {
                        requirement.contract.as_str()
                            == protocol_types::extension_ui::STATIC_VIEWS_CONTRACT
                    });
                    let chrome_bytes = package.files.remove("chrome.json");
                    let chrome_declared = package.manifest.requires.iter().any(|requirement| {
                        requirement.contract.as_str()
                            == protocol_types::extension_ui::STATIC_CHROME_CONTRACT
                    });
                    if view_bytes.is_some() != views_declared
                        || chrome_bytes.is_some() != chrome_declared
                        || ((view_bytes.is_some() || chrome_bytes.is_some())
                            && !package.files.contains_key("contributions.json"))
                        || view_bytes
                            .as_ref()
                            .is_some_and(|bytes| bytes.len() > 256 * 1024)
                        || chrome_bytes
                            .as_ref()
                            .is_some_and(|bytes| bytes.len() > 256 * 1024)
                    {
                        failures.insert(
                            id.as_str().to_owned(),
                            "表示宣言または契約が不正です".into(),
                        );
                        continue;
                    }
                    let contribution = match package.files.remove("contributions.json") {
                        None => None,
                        Some(bytes) => {
                            if !package.manifest.requires.iter().any(|requirement| {
                                requirement.contract.as_str()
                                    == protocol_types::extension_ui::STATIC_CONTRIBUTIONS_CONTRACT
                            }) {
                                failures.insert(
                                    id.as_str().to_owned(),
                                    "拡張宣言の契約が指定されていません".to_owned(),
                                );
                                continue;
                            }
                            if bytes.len() > 256 * 1024 {
                                failures.insert(
                                    id.as_str().to_owned(),
                                    "拡張宣言のサイズが上限を超えています".to_owned(),
                                );
                                continue;
                            }
                            let parsed: Result<
                                protocol_types::extension_ui::StaticContributions,
                                _,
                            > = serde_json::from_slice(&bytes);
                            match parsed {
                                Ok(declaration) if declaration.validate(id.as_str()).is_ok() => {
                                    let views = match view_bytes {
                                        Some(bytes) => {
                                            let parsed: Result<
                                                protocol_types::extension_ui::StaticViews,
                                                _,
                                            > = serde_json::from_slice(&bytes);
                                            match parsed {
                                                Ok(views)
                                                    if views
                                                        .validate(id.as_str(), &declaration)
                                                        .is_ok() =>
                                                {
                                                    Some(views)
                                                }
                                                _ => {
                                                    failures.insert(
                                                        id.as_str().to_owned(),
                                                        "表示宣言が不正です".into(),
                                                    );
                                                    continue;
                                                }
                                            }
                                        }
                                        None => None,
                                    };
                                    let chrome = match chrome_bytes {
                                        Some(bytes) => {
                                            let parsed: Result<
                                                protocol_types::extension_ui::StaticChrome,
                                                _,
                                            > = serde_json::from_slice(&bytes);
                                            match parsed {
                                                Ok(chrome)
                                                    if chrome.validate(id.as_str()).is_ok() =>
                                                {
                                                    Some(chrome)
                                                }
                                                _ => {
                                                    failures.insert(
                                                        id.as_str().to_owned(),
                                                        "パネル外宣言が不正です".into(),
                                                    );
                                                    continue;
                                                }
                                            }
                                        }
                                        None => None,
                                    };
                                    let payload = protocol_wire::HostExtensionContributions {
                                        extension_id: id.as_str().to_owned(),
                                        declaration,
                                        views,
                                        chrome,
                                    };
                                    let encoded_size = serde_json::to_vec(&payload)
                                        .map_or(usize::MAX, |encoded| {
                                            encoded.len().saturating_add(1)
                                        });
                                    if total_declaration_bytes.saturating_add(encoded_size)
                                        > 256 * 1024
                                    {
                                        failures.insert(
                                            id.as_str().to_owned(),
                                            "拡張宣言のサイズが上限を超えています".to_owned(),
                                        );
                                        continue;
                                    }
                                    total_declaration_bytes += encoded_size;
                                    Some(payload)
                                }
                                _ => {
                                    failures.insert(
                                        id.as_str().to_owned(),
                                        "拡張宣言が不正です".to_owned(),
                                    );
                                    continue;
                                }
                            }
                        }
                    };
                    let requires_native = package.manifest.requires.iter().any(|requirement| {
                        requirement.contract.as_str() == host_extension_runtime::NATIVE_ABI_CONTRACT
                    });
                    if requires_native && !requires_runtime {
                        failures.insert(
                            id.as_str().to_owned(),
                            "native 拡張にライフサイクル契約がありません".into(),
                        );
                        continue;
                    }
                    if requires_native
                        && !package.manifest.requires.iter().any(|requirement| {
                            requirement.contract.as_str()
                                == host_extension_runtime::DISPATCH_CONTRACT
                        })
                    {
                        failures.insert(
                            id.as_str().to_owned(),
                            "native 拡張に dispatch 契約がありません".into(),
                        );
                        continue;
                    }
                    if requires_native {
                        if !package.signature_verified() {
                            failures.insert(
                                id.as_str().to_owned(),
                                "native 拡張には信頼済み鍵の署名が必要です".into(),
                            );
                            continue;
                        }
                        let path = if cfg!(all(windows, target_arch = "x86_64")) {
                            "native/windows-x86_64.dll"
                        } else {
                            ""
                        };
                        let Some(bytes) = package.files.remove(path) else {
                            failures.insert(
                                id.as_str().to_owned(),
                                "この Host 用の native image がありません".into(),
                            );
                            continue;
                        };
                        if bytes.is_empty() || bytes.len() > 8 * 1024 * 1024 {
                            failures.insert(
                                id.as_str().to_owned(),
                                "native image のサイズが不正です".into(),
                            );
                            continue;
                        }
                        runtime_ids.push(id.as_str().to_owned());
                        native_components.push(ComponentImage {
                            id: id.as_str().to_owned(),
                            bytes,
                            require_dispatch: true,
                        });
                    } else if requires_runtime {
                        match package.files.remove("extension.wasm") {
                            Some(bytes) => {
                                runtime_ids.push(id.as_str().to_owned());
                                components.push(ComponentImage {
                                    id: id.as_str().to_owned(),
                                    bytes,
                                    require_dispatch: package.manifest.requires.iter().any(
                                        |requirement| {
                                            requirement.contract.as_str()
                                                == host_extension_runtime::DISPATCH_CONTRACT
                                        },
                                    ),
                                });
                            }
                            None => {
                                failures.insert(
                                    id.as_str().to_owned(),
                                    "ライフサイクル契約を要求する component がありません"
                                        .to_owned(),
                                );
                                continue;
                            }
                        }
                    } else {
                        data_active.push(id.as_str().to_owned());
                    }
                    if let Some(payload) = contribution {
                        contributions.push(StartupContribution {
                            payload,
                            requires_runtime,
                        });
                    }
                    if requires_runtime {
                        // 認可に必要なのは署名検証済み manifest の識別情報だけ。
                        package.files.clear();
                        if let Ok(mut packages) = self.runtime_packages.lock() {
                            packages.insert(id.as_str().to_owned(), package);
                        }
                    }
                }
                Err(error) => {
                    failures.insert(id.as_str().to_owned(), error.to_string());
                }
            }
        }
        (
            components,
            contributions,
            data_active,
            runtime_ids,
            failures,
            native_components,
        )
    }
}
