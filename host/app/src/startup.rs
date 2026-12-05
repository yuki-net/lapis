use super::*;

impl BackendHost {
    pub fn start() -> Result<Self, BackendServiceError> {
        Self::start_inner(None, false, false)
    }

    pub fn start_with_state_directory(directory: PathBuf) -> Result<Self, BackendServiceError> {
        Self::start_inner(Some(directory), false, false)
    }

    /// ローカル開発に限り、署名のない拡張 package の導入と実行を許可する。
    pub fn start_development_with_state_directory(
        directory: PathBuf,
    ) -> Result<Self, BackendServiceError> {
        Self::start_inner(Some(directory), true, false)
    }

    /// 署名済み同梱物に限り、開発中の同一版更新を反映する。
    pub fn start_with_development_bundles(directory: PathBuf) -> Result<Self, BackendServiceError> {
        Self::start_inner(Some(directory), false, true)
    }

    fn start_inner(
        state_directory: Option<PathBuf>,
        development: bool,
        development_refresh: bool,
    ) -> Result<Self, BackendServiceError> {
        let mut state = BackendState::new([]).map_err(BackendServiceError::State)?;
        let store = match &state_directory {
            Some(directory) => {
                std::fs::create_dir_all(directory).map_err(|_| BackendServiceError::Unavailable)?;
                let path = directory.join("workspaces.sqlite3");
                Some(Mutex::new(
                    host_platform::WorkspaceStore::open(&path)
                        .map_err(|_| BackendServiceError::Unavailable)?,
                ))
            }
            None => None,
        };
        let extensions = Arc::new(if development {
            crate::extensions::HostExtensions::load_with_development(
                state_directory.as_deref(),
                true,
            )
        } else {
            crate::extensions::HostExtensions::load(state_directory.as_deref())
        });
        let bundled_failure = if state_directory.is_some() {
            std::env::current_exe()
                .ok()
                .and_then(|exe| {
                    exe.parent().map(|parent| {
                        if development_refresh {
                            extensions.install_bundled_with_refresh(
                                &parent.join("bundled-extensions"),
                                true,
                            )
                        } else {
                            extensions.install_bundled(&parent.join("bundled-extensions"))
                        }
                    })
                })
                .and_then(Result::err)
        } else {
            None
        };
        let (
            components,
            extension_contributions,
            extension_data_active,
            extension_runtime_ids,
            mut extension_startup_errors,
            native_components,
        ) = extensions.startup_components();
        if let Some(error) = bundled_failure {
            extension_startup_errors.insert("bundled".to_owned(), error);
        }
        let workspaces = Arc::new(Mutex::new(HashMap::new()));
        #[cfg(windows)]
        let extension_pty = Arc::new(crate::extension_pty::PtyBroker::with_guard(
            Arc::clone(&extensions),
            Arc::clone(&workspaces),
            state.resource_guard(),
        ));
        #[cfg(windows)]
        {
            let broker = Arc::downgrade(&extension_pty);
            state
                .resource_guard()
                .add_check(Arc::new(move |root| {
                    broker
                        .upgrade()
                        .ok_or_else(|| "PTY service unavailable".to_owned())?
                        .active_in(root)
                }))
                .map_err(|_| BackendServiceError::Unavailable)?;
        }
        // 拡張イベントの発行を許すのは、起動時に検証した導入済み・有効化済みの拡張だけ。
        state.set_extension_publishers(extension_runtime_ids.iter().cloned());
        let path_extensions = extensions.path_extensions().map_err(|message| {
            BackendServiceError::State(host_runtime::BackendStateError::Operation(message))
        })?;
        let path_resolver = path_extensions.resolver;
        let path_extension_ids = path_extensions.declared;
        // Terminal の出力は、要求への応答ではなく Workspace の event として
        // 接続中の全 Client へ配る。Runtime がこの受信口を毎ループで汲み出す。
        let (terminal_outputs, terminal_events) = std::sync::mpsc::channel();
        let terminals = Arc::new(host_local_terminal::TerminalService::new(
            host_local_terminal::LocalTerminalHost::new(Arc::new(
                host_local_process::pty::LocalPtyService::default(),
            )),
            Arc::new(move |output| {
                let _ = terminal_outputs.send(output);
            }),
        ));
        state.set_terminal_outputs(terminal_events);
        {
            // Terminal は ResourceGuard の対象外なので、破棄予約時に稼働中 PTY を見る。
            let terminals = Arc::downgrade(&terminals);
            state
                .resource_guard()
                .add_check(Arc::new(move |root| {
                    terminals
                        .upgrade()
                        .ok_or_else(|| "Terminal service unavailable".to_owned())?
                        .active_in(root)
                        .map_err(|error| error.to_string())
                }))
                .map_err(|_| BackendServiceError::Unavailable)?;
        }
        let service = BackendService::start(state)?;
        // 拡張プロセスからの broker 呼び出しを受ける handler。監視通知の送信 queue は
        // supervisor 起動後に確定するため、slot 経由で hub へ渡す。
        let watch_slot: Arc<
            std::sync::OnceLock<host_extension_runtime::supervisor::WatchEventQueue>,
        > = Arc::new(std::sync::OnceLock::new());
        let event_hub = Arc::new(crate::extension_events::ExtensionEventHub::new(
            service.clone(),
            Arc::clone(&extensions),
            Arc::clone(&watch_slot),
        ));
        let host_calls: Arc<dyn host_extension_runtime::supervisor::HostCallHandler> =
            Arc::new(crate::extension_events::ExtensionHostCalls::new(
                event_hub,
                #[cfg(windows)]
                Arc::clone(&extension_pty),
            ));
        let extension_host = if components.is_empty() && native_components.is_empty() {
            None
        } else {
            match extensions.worker_executable() {
                Some(path) => {
                    #[cfg(windows)]
                    // startup_components は native image の署名・契約と対象 OS を検証済み。
                    let supervisor = unsafe {
                        host_extension_runtime::supervisor::ExtensionSupervisor::start_with_verified_native(
                            path.to_path_buf(),
                            components,
                            native_components,
                            Some(host_calls),
                        )
                    };
                    #[cfg(not(windows))]
                    let supervisor =
                        host_extension_runtime::supervisor::ExtensionSupervisor::start_with_handler(
                            path.to_path_buf(),
                            components,
                            Some(host_calls),
                        );
                    Some(supervisor)
                }
                None => {
                    extension_startup_errors.insert(
                        "host".to_owned(),
                        "拡張ホストの配置を解決できません".to_owned(),
                    );
                    None
                }
            }
        };
        if let Some(supervisor) = &extension_host {
            let _ = watch_slot.set(supervisor.watch_events());
        }
        let processes = host_local_process::LocalProcessRegistry::new(
            protocol_types::process::ProcessOrigin::Host,
        );
        let host = Self {
            inner: Arc::new(HostInner {
                service,
                workspaces,
                next_session: AtomicU64::new(1),
                state_directory,
                store,
                extensions,
                path_resolver,
                path_extension_ids,
                extension_host,
                #[cfg(windows)]
                extension_pty,
                extension_contributions,
                extension_data_active,
                extension_runtime_ids,
                extension_startup_errors,
                processes,
                terminals,
            }),
        };
        if let Some(store) = &host.inner.store {
            let records = store
                .lock()
                .map_err(|_| BackendServiceError::Unavailable)?
                .list()
                .map_err(|_| BackendServiceError::Unavailable)?;
            for record in records {
                let canonical = match record.root.canonicalize() {
                    Ok(root) => root,
                    Err(_) => {
                        eprintln!("保存されたWorkspaceを復元できません。登録情報は保持します。");
                        continue;
                    }
                };
                host.register_workspace(&canonical)?;
            }
        }
        Ok(host)
    }
}
