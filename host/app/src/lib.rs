//! 実行資源を組み立て、接続とは独立して Runtime を所有する Host。
mod client;
mod local;
mod oidc;
mod profile;
mod remote_handler;
pub use local::run_managed_host;
pub use local_identity::HostIdentity;
pub use oidc::{HostOidc, configured as oidc_configured, from_env as oidc_from_env};
pub use profile::{
    HostInvitation, HostProfileInfo, OidcProfile, host_profile_info, open_host_file,
    read_invitation, write_invitation, write_invitation_replacing, write_oidc_profile,
};
pub use remote_handler::HostRemoteHandler;
mod document;
pub use client::{BackendClient, ExtensionConnection};
mod extension_events;
#[cfg(windows)]
mod extension_pty;
mod extensions;
mod features;
mod git_bridge;
mod host_terminals;
mod session_view;
mod workbench;
mod workspace;
/// Hostが提供する操作だけをペアリングで許可する。
pub fn supported_capabilities() -> client_api::CapabilitySet {
    use client_api::{CapabilityId, CapabilitySet, capability::*};
    CapabilitySet::try_new(
        [
            WORKSPACES,
            WORKSPACES_CONNECT,
            WORKSPACES_SWITCH,
            WORKSPACES_REGISTER,
            WORKSPACE_SYNC,
            WORKBENCH_WRITE,
            FILES_READ,
            FILES_WRITE,
            DOCUMENTS_READ,
            DOCUMENTS_WRITE,
            "workspace.git.read",
            "workspace.git.write",
            "workspace.process.read",
            "workspace.process.control",
            "workspace.terminal",
            EXTENSIONS_READ,
            EXTENSIONS_MANAGE,
            EXTENSIONS_EXECUTE,
        ]
        .map(|name| CapabilityId::try_new(name).expect("built-in capability")),
    )
    .expect("bounded capabilities")
}

use backend_state::{
    BackendService, BackendServiceError, BackendState, EmbeddedClient, WorkspaceRegistration,
};
use client_api::{SessionId, WorkspaceId};
use platform::LocalWorkspaceRepository;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

#[derive(Clone)]
pub struct BackendHost {
    inner: Arc<HostInner>,
}

pub(crate) struct HostInner {
    service: BackendService,
    workspaces: Arc<Mutex<HashMap<PathBuf, WorkspaceId>>>,
    next_session: AtomicU64,
    state_directory: Option<PathBuf>,
    store: Option<Mutex<platform::WorkspaceStore>>,
    /// 導入済み拡張の目録。state directory が無い Host は持たない。
    extensions: Arc<crate::extensions::HostExtensions>,
    /// 実行中の拡張のうち git 契約を宣言した git 拡張の ID (#446 part 2)。
    git_extension: Option<String>,
    /// 拡張の有効状態と実行中のプロセスは Host 起動時に固定する。
    extension_host: Option<extension_runtime::supervisor::ExtensionSupervisor>,
    #[cfg(windows)]
    extension_pty: Arc<crate::extension_pty::PtyBroker>,
    extension_contributions: Vec<crate::extensions::StartupContribution>,
    extension_data_active: Vec<String>,
    extension_runtime_ids: Vec<String>,
    extension_startup_errors: std::collections::BTreeMap<String, String>,
    /// Host 自身と Host が spawn したプロセスのレジストリ。
    processes: Arc<dyn process::ProcessRegistry>,
    /// Host が直接所有する Terminal。拡張 PTY とは別のレジストリで、Host の
    /// `TerminalService` だけが保持する。session の終了と Workspace の破棄で回収する。
    terminals: Arc<local_terminal::TerminalService>,
}

impl HostInner {
    /// 呼び出し元の認可は transport が行う。実行中の契約宣言を必ず確認する。
    pub(crate) fn dispatch_extension(
        &self,
        request: &client_api::HostExtensionDispatchRequest,
        session: &client_api::SessionId,
        workspace: &client_api::WorkspaceId,
    ) -> Result<client_api::HostExtensionDispatchResponse, String> {
        if request
            .operation
            .starts_with(extension_runtime::SYSTEM_OPERATION_PREFIX)
        {
            return Err("reserved extension operation".into());
        }
        if !self.extensions.declares_dispatch(&request.id)? {
            return Err("拡張が dispatch 契約を宣言していません".into());
        }
        // git 拡張への git.v1.* 操作は拡張単位の能力承認を要する (#446 part 3)。
        // wire の workspace.git.read / write がこの承認へ写像され、書き込み操作は
        // 「承認済みコマンド実行」として扱う。未承認なら dispatch しない。
        if self.git_extension.as_deref() == Some(request.id.as_str())
            && let Some(capability) = crate::git_bridge::required_capability(&request.operation)
            && !self
                .extensions
                .git_capability_granted(&request.id, capability)?
        {
            return Err(serde_json::json!({
                "kind": "forbidden",
                "message": format!("{capability} is not approved for {}", request.id),
            })
            .to_string());
        }
        let host = self
            .extension_host
            .as_ref()
            .ok_or("拡張ホストが停止しています")?;
        let context = extension_runtime::InvocationContext {
            session: session.as_str().to_owned(),
            workspace: workspace.as_str().to_owned(),
        };
        let result = host.dispatch_with_context(
            &request.id,
            &request.operation,
            &request.payload,
            &context,
        )?;
        Ok(client_api::HostExtensionDispatchResponse {
            id: request.id.clone(),
            operation: request.operation.clone(),
            result,
        })
    }

    /// パスから永続 ID を得る。state directory が無い場合はパスから導出する。
    fn workspace_id(&self, root: &Path) -> Result<WorkspaceId, BackendServiceError> {
        let Some(store) = &self.store else {
            return Ok(workspace_id_for_root(root));
        };
        let store = store.lock().map_err(|_| BackendServiceError::Unavailable)?;
        let record = store
            .register(root)
            .map_err(|_| BackendServiceError::Unavailable)?;
        WorkspaceId::try_new(record.id).map_err(|_| BackendServiceError::Unavailable)
    }
}

/// state directory が無い場合の暫定 ID。パスから導出し、再起動しても同じ値になる。
fn workspace_id_for_root(root: &Path) -> WorkspaceId {
    use sha2::{Digest, Sha256};
    let key = format!("{:x}", Sha256::digest(root.as_os_str().as_encoded_bytes()));
    WorkspaceId::try_new(format!("workspace-{key}")).expect("bounded workspace id")
}

impl remote::WorkspaceResolver for BackendHost {
    fn host_id(&self) -> Option<String> {
        BackendHost::host_id(self)
    }

    fn primary_workspace(&self) -> Option<WorkspaceId> {
        self.default_workspace()
    }

    fn contains(&self, workspace_id: &WorkspaceId) -> bool {
        self.workspace_exists(workspace_id)
    }
}

impl BackendHost {
    pub fn workspaces(&self) -> Arc<dyn ::workspace::WorkspaceRepository> {
        BackendClient::from(self.clone()).workspaces()
    }
    pub fn documents(&self) -> Arc<dyn ::document::DocumentConnection> {
        BackendClient::from(self.clone()).documents()
    }
    /// Workspace の view state を Session 間で共有する接続。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn session_view(&self) -> Arc<dyn ::workbench::SessionViewConnection> {
        BackendClient::from(self.clone()).session_view()
    }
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
                    platform::WorkspaceStore::open(&path)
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
        // git 拡張の extension.event は既存の git.* event へ再配信する (#446 part 2)。
        let git_extension = extensions.git_extension_id();
        if let Some(id) = &git_extension {
            state.set_git_event_extension(id.clone());
        }
        let service = BackendService::start(state)?;
        // 拡張プロセスからの broker 呼び出しを受ける handler。監視通知の送信 queue は
        // supervisor 起動後に確定するため、slot 経由で hub へ渡す。
        let watch_slot: Arc<std::sync::OnceLock<extension_runtime::supervisor::WatchEventQueue>> =
            Arc::new(std::sync::OnceLock::new());
        let event_hub = Arc::new(crate::extension_events::ExtensionEventHub::new(
            service.clone(),
            Arc::clone(&extensions),
            Arc::clone(&watch_slot),
        ));
        let host_calls: Arc<dyn extension_runtime::supervisor::HostCallHandler> =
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
                        extension_runtime::supervisor::ExtensionSupervisor::start_with_verified_native(
                            path.to_path_buf(),
                            components,
                            native_components,
                            Some(host_calls),
                        )
                    };
                    #[cfg(not(windows))]
                    let supervisor =
                        extension_runtime::supervisor::ExtensionSupervisor::start_with_handler(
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
        let processes = local_process::LocalProcessRegistry::new(process::ProcessOrigin::Host);
        let terminals = Arc::new(local_terminal::TerminalService::new(
            local_terminal::LocalTerminalHost::new(Arc::new(
                local_process::pty::LocalPtyService::default(),
            )),
        ));
        let host = Self {
            inner: Arc::new(HostInner {
                service,
                workspaces,
                next_session: AtomicU64::new(1),
                state_directory,
                store,
                extensions,
                git_extension,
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

    pub fn service(&self) -> BackendService {
        self.inner.service.clone()
    }

    /// 有効状態の設定とは別に、現在の拡張ホストの実行状態を返す。
    pub fn extension_host_status(&self) -> Option<extension_runtime::supervisor::SupervisorStatus> {
        self.inner.extension_host.as_ref().map(|host| host.status())
    }

    /// 呼び出し元の認可は transport が行う。実行中の契約宣言を必ず確認する。
    pub fn dispatch_extension(
        &self,
        request: &client_api::HostExtensionDispatchRequest,
        session: &client_api::SessionId,
        workspace: &client_api::WorkspaceId,
    ) -> Result<client_api::HostExtensionDispatchResponse, String> {
        self.inner.dispatch_extension(request, session, workspace)
    }

    fn extension_session_disconnected(
        &self,
        session: &client_api::SessionId,
        workspace: &client_api::WorkspaceId,
    ) {
        if let Some(host) = &self.inner.extension_host {
            host.session_disconnected(extension_runtime::InvocationContext {
                session: session.as_str().to_owned(),
                workspace: workspace.as_str().to_owned(),
            });
        }
    }

    /// 署名不正や旧形式など、起動時に検証できなかった拡張。
    pub fn extension_startup_errors(&self) -> &std::collections::BTreeMap<String, String> {
        &self.inner.extension_startup_errors
    }

    pub fn register_workspace(&self, root: &Path) -> Result<WorkspaceId, BackendServiceError> {
        if let Some(id) = self
            .inner
            .workspaces
            .lock()
            .map_err(|_| BackendServiceError::Unavailable)?
            .get(root)
            .cloned()
        {
            return Ok(id);
        }
        let root = root
            .canonicalize()
            .map_err(|_| BackendServiceError::Unavailable)?;
        let mut workspaces = self
            .inner
            .workspaces
            .lock()
            .map_err(|_| BackendServiceError::Unavailable)?;
        if let Some(workspace_id) = workspaces.get(&root) {
            return Ok(workspace_id.clone());
        }
        if !root.is_dir() {
            return Err(BackendServiceError::Unavailable);
        }
        let workspace_id = self.inner.workspace_id(&root)?;
        let mut registration = WorkspaceRegistration::new(
            workspace_id.clone(),
            root.file_name().unwrap_or_default().to_string_lossy(),
            root.clone(),
            Arc::new(LocalWorkspaceRepository::new(root.clone())),
        )
        .with_processes(self.inner.processes.clone());
        // git wire 操作は git 拡張へのディスパッチで実行する (#446 part 2)。
        if let Some(id) = &self.inner.git_extension {
            registration =
                registration.with_git_executor(crate::git_bridge::GitExtensionExecutor::new(
                    Arc::downgrade(&self.inner),
                    id.clone(),
                ));
        }
        if let Some(directory) = &self.inner.state_directory {
            let path = directory
                .join("workbench")
                .join(format!("{}.json", workspace_id.as_str()));
            registration = registration
                .with_workbench_persistence(Arc::new(platform::LocalWorkbenchStore::new(path)));
        }
        self.inner.service.register_workspace(registration)?;
        workspaces.insert(root.clone(), workspace_id.clone());
        Ok(workspace_id)
    }

    /// 接続先 Workspace を指定しなかった Client に提示する既定 Workspace。
    pub fn default_workspace(&self) -> Option<WorkspaceId> {
        if let Some(store) = &self.inner.store
            && let Ok(store) = store.lock()
            && let Ok(Some(record)) = store.primary()
            && let Ok(id) = WorkspaceId::try_new(record.id)
        {
            return Some(id);
        }
        let workspaces = self.inner.workspaces.lock().ok()?;
        workspaces
            .values()
            .min_by(|left, right| left.as_str().cmp(right.as_str()))
            .cloned()
    }

    /// Host の永続的な同一性。state directory が無い場合は `None`。
    pub fn host_id(&self) -> Option<String> {
        let store = self.inner.store.as_ref()?;
        let store = store.lock().ok()?;
        store.host_id().ok()
    }

    /// Workspace ID が Host に登録されているか。
    pub fn workspace_exists(&self, workspace_id: &WorkspaceId) -> bool {
        if let Some(store) = &self.inner.store
            && let Ok(store) = store.lock()
            && let Ok(records) = store.list()
        {
            return records
                .iter()
                .any(|record| record.id == workspace_id.as_str());
        }
        self.inner
            .workspaces
            .lock()
            .map(|workspaces| workspaces.values().any(|known| known == workspace_id))
            .unwrap_or(false)
    }

    /// 既定 Workspace へ接続する。
    pub fn connect(&self, root: &Path) -> Result<EmbeddedClient, BackendServiceError> {
        let workspace_id = self.register_workspace(root)?;
        self.connect_workspace(workspace_id)
    }

    pub(crate) fn connect_workspace(
        &self,
        workspace_id: WorkspaceId,
    ) -> Result<EmbeddedClient, BackendServiceError> {
        let sequence = self.inner.next_session.fetch_add(1, Ordering::Relaxed);
        let session_id =
            SessionId::try_new(format!("desktop-{sequence}")).expect("bounded session id");
        EmbeddedClient::connect(self.service(), session_id, workspace_id)
    }

    pub fn git(&self) -> Arc<dyn git::GitConnection> {
        BackendClient::from(self.clone()).git()
    }
    pub fn processes(&self) -> Arc<dyn process::ProcessConnection> {
        BackendClient::from(self.clone()).processes()
    }
    /// Host が所有する Terminal。Desktop の in-process 接続とリモート接続で共有する。
    pub fn terminals(&self) -> Arc<dyn terminal::TerminalBackend> {
        BackendClient::from(self.clone()).terminals()
    }

    pub(crate) fn terminals_service(&self) -> Arc<local_terminal::TerminalService> {
        Arc::clone(&self.inner.terminals)
    }

    /// 登録済み Workspace の Host 上の root。Terminal の path 解決に使う。
    pub(crate) fn workspace_root(&self, workspace: &WorkspaceId) -> Option<PathBuf> {
        self.inner
            .workspaces
            .lock()
            .ok()?
            .iter()
            .find(|(_, id)| *id == workspace)
            .map(|(root, _)| root.clone())
    }

    /// 導入済み拡張の目録を宣言として返す。Host の state directory が正本。
    pub fn extensions(&self) -> Result<client_api::HostExtensionsListResponse, String> {
        let mut response = self.inner.extensions.list()?;
        let status = self.extension_host_status();
        let active = match &status {
            Some(extension_runtime::supervisor::SupervisorStatus::Running { active, .. }) => {
                active.clone()
            }
            _ => Vec::new(),
        };
        for entry in &mut response.extensions {
            entry.active = if self.inner.extension_data_active.contains(&entry.id) {
                Some(true)
            } else if self.inner.extension_runtime_ids.contains(&entry.id) {
                match &status {
                    Some(extension_runtime::supervisor::SupervisorStatus::Starting) => None,
                    _ => Some(active.contains(&entry.id)),
                }
            } else {
                Some(false)
            };
        }
        response.contributions = self
            .inner
            .extension_contributions
            .iter()
            .filter(|item| item.available(&active))
            .map(|item| item.payload.clone())
            .collect();
        Ok(response)
    }

    /// `.lapis` package を読み込み、目録へ宣言を登録する。
    ///
    /// Host の管理操作であり、リモートの Client には公開しない。反映（有効な拡張の
    /// 読み込み）は入口の再起動で行う。
    pub fn install_extension(
        &self,
        package: &Path,
        enabled: bool,
    ) -> Result<extensions_entry::InstallOutcome, String> {
        self.inner.extensions.install(package, enabled)
    }

    /// 拡張を有効化・無効化する。反映は入口の再起動で行う。
    pub fn set_extension_enabled(
        &self,
        id: &str,
        enabled: bool,
    ) -> Result<Option<extensions_entry::Registration>, String> {
        self.inner.extensions.set_enabled(id, enabled)
    }

    pub fn extension_capabilities(
        &self,
        id: &str,
    ) -> Result<client_api::HostExtensionCapabilitiesResponse, String> {
        self.inner.extensions.capabilities(id)
    }

    pub fn set_extension_capability(
        &self,
        request: &client_api::HostExtensionSetCapabilityRequest,
    ) -> Result<client_api::HostExtensionSetCapabilityResponse, String> {
        match request.capability.as_str() {
            // git 能力（#446 part 3）。wire の workspace.git.read / write の承認へ写像する。
            capability @ (crate::git_bridge::GIT_READ_CAPABILITY
            | crate::git_bridge::GIT_WRITE_CAPABILITY)
                if request.version == crate::git_bridge::GIT_CAPABILITY_VERSION =>
            {
                self.inner.extensions.set_capability_approval(
                    &request.id,
                    capability,
                    &request.version,
                    request.approved,
                    &request.manifest_digest,
                )?;
            }
            "process.pty" if request.version == "1.0.0" => {
                #[cfg(windows)]
                self.inner.extension_pty.set_approval(
                    &request.id,
                    request.approved,
                    &request.manifest_digest,
                )?;
                #[cfg(not(windows))]
                {
                    if request.approved {
                        return Err("この Host は PTY 能力を提供していません".into());
                    }
                    let id = extensions_entry::ExtensionPackageId::try_new(&request.id)
                        .map_err(|error| error.to_string())?;
                    let capability = extensions_entry::ContractId::try_new(&request.capability)
                        .map_err(|error| error.to_string())?;
                    self.inner.extensions.revoke_capability(&id, &capability)?;
                }
            }
            _ => return Err("未対応の能力です".into()),
        }
        Ok(client_api::HostExtensionSetCapabilityResponse {
            id: request.id.clone(),
            manifest_digest: request.manifest_digest.clone(),
            capability: request.capability.clone(),
            version: request.version.clone(),
            approved: request.approved,
        })
    }

    /// 導入済み package を取り除く。拡張データは残す。
    ///
    /// 同梱拡張（`bundled`）は `BUNDLED_EXTENSION` の code を含む error で拒否される（#463）。
    pub fn remove_extension(&self, id: &str) -> Result<(), String> {
        self.inner.extensions.remove(id)
    }
}
