use crate::{BackendHost, HostProfileInfo};
use backend_state::{BackendEventReceiver, BackendServiceError, EmbeddedClient};
use client_api::{RequestBody, ResponseBody, SessionId, WorkspaceId, WorkspaceRelativePath};
use remote::{QuicConnection, QuicConnectionConfig};
use std::{
    path::{Component, Path, PathBuf},
    sync::Arc,
};

/// cargo testの実行ファイルも含め、同じ出力ディレクトリのHostを指定する。
fn host_executable(current: &Path) -> std::io::Result<PathBuf> {
    let mut dir = current
        .parent()
        .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
    if dir.ends_with("deps")
        && let Some(parent) = dir.parent()
    {
        dir = parent;
    }
    Ok(dir.join(format!("lapis-host{}", std::env::consts::EXE_SUFFIX)))
}

/// Desktop向けportの変換を共有し、資源の所有者と接続先を分離する。
#[derive(Clone)]
pub struct BackendClient {
    source: Source,
}
#[derive(Clone)]
enum Source {
    Embedded(BackendHost),
    Local(Arc<crate::local::LocalHosts>),
    Quic {
        root: PathBuf,
        config: Arc<QuicConnectionConfig>,
    },
}

#[derive(Clone)]
pub(crate) enum Client {
    Embedded(EmbeddedClient),
    Quic(QuicConnection),
}

/// 拡張操作で認証済み Session を共有する接続。Drop は Host の資源を終了しない。
#[derive(Clone)]
pub struct ExtensionConnection {
    client: Client,
    embedded: Option<BackendHost>,
    _embedded_guard: Option<Arc<EmbeddedExtensionGuard>>,
}

struct EmbeddedExtensionGuard {
    host: BackendHost,
    session: SessionId,
    workspace: WorkspaceId,
}

impl Drop for EmbeddedExtensionGuard {
    fn drop(&mut self) {
        self.host
            .extension_session_disconnected(&self.session, &self.workspace);
    }
}

impl ExtensionConnection {
    pub fn workspace_id(&self) -> &WorkspaceId {
        self.client.workspace_id()
    }

    /// 再接続した場合は Host が新しい Session ID を発行する。
    pub fn session_id(&self) -> Option<SessionId> {
        self.client.session_id()
    }

    /// 呼び出しは worker で行う。
    pub fn dispatch(
        &self,
        request: client_api::HostExtensionDispatchRequest,
    ) -> Result<client_api::HostExtensionDispatchResponse, BackendServiceError> {
        if let Some(host) = &self.embedded {
            let session = self
                .client
                .session_id()
                .ok_or(BackendServiceError::Unavailable)?;
            return host
                .dispatch_extension(&request, &session, self.client.workspace_id())
                .map_err(BackendServiceError::Connection);
        }
        match self
            .client
            .request(RequestBody::HostExtensionDispatch(request.clone()))?
        {
            ResponseBody::HostExtensionDispatch(response)
                if response.id == request.id && response.operation == request.operation =>
            {
                Ok(response)
            }
            ResponseBody::Error(error) => Err(BackendServiceError::Connection(
                error
                    .detail
                    .unwrap_or_else(|| error.code.as_str().to_owned()),
            )),
            _ => Err(BackendServiceError::Unavailable),
        }
    }
}
impl Client {
    pub(crate) fn workspace_id(&self) -> &WorkspaceId {
        match self {
            Self::Embedded(client) => client.workspace_id(),
            Self::Quic(client) => client.workspace_id(),
        }
    }
    /// この接続の Session。Remote が未認証なら `None`。
    pub(crate) fn session_id(&self) -> Option<SessionId> {
        match self {
            Self::Embedded(client) => Some(client.session_id().clone()),
            Self::Quic(client) => client.session_id(),
        }
    }
    pub(crate) fn request(&self, body: RequestBody) -> Result<ResponseBody, BackendServiceError> {
        match self {
            Self::Embedded(client) => client.request(body),
            Self::Quic(client) => client.request(body),
        }
    }
    pub(crate) fn subscribe(&self) -> Result<BackendEventReceiver, BackendServiceError> {
        match self {
            Self::Embedded(client) => client.subscribe(),
            Self::Quic(client) => client.subscribe(),
        }
    }
}

impl From<BackendHost> for BackendClient {
    fn from(host: BackendHost) -> Self {
        Self {
            source: Source::Embedded(host),
        }
    }
}

impl BackendClient {
    pub fn local(executable: PathBuf, directory: PathBuf) -> Self {
        Self {
            source: Source::Local(Arc::new(crate::local::LocalHosts::new(
                executable, directory,
            ))),
        }
    }
    /// 現在のbinaryと同じディレクトリから `lapis-host` を解決し、Local Host を作成する。
    pub fn local_default() -> Result<Self, BackendServiceError> {
        Self::local_in(Self::user_directory()?.join("hosts"))
    }
    pub fn local_in(directory: PathBuf) -> Result<Self, BackendServiceError> {
        let current = std::env::current_exe().map_err(|_| BackendServiceError::Unavailable)?;
        let host_exe = host_executable(&current).map_err(|_| BackendServiceError::Unavailable)?;
        Ok(Self::local(host_exe, directory))
    }
    pub fn user_directory() -> Result<PathBuf, BackendServiceError> {
        let base = std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("XDG_STATE_HOME"))
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/state"))
            })
            .ok_or(BackendServiceError::Unavailable)?;
        Ok(base.join("Lapis"))
    }
    pub(crate) fn default_root(&self) -> Result<PathBuf, BackendServiceError> {
        match &self.source {
            Source::Embedded(_) | Source::Local(_) => {
                std::env::current_dir().map_err(|_| BackendServiceError::Unavailable)
            }
            Source::Quic { root, .. } => Ok(root.clone()),
        }
    }
    /// 接続中の Host を UI に表示するための名前と永続 ID。
    pub fn host_info(&self) -> Option<HostProfileInfo> {
        match &self.source {
            Source::Embedded(host) => Some(HostProfileInfo {
                name: "Local Host".to_owned(),
                host_id: host.host_id(),
            }),
            Source::Local(hosts) => hosts.info(),
            Source::Quic { .. } => None,
        }
    }
    /// rootはClient内だけの表示上の名前空間。RemoteのOS pathとしては使用しない。
    pub fn remote(
        root: PathBuf,
        mut config: QuicConnectionConfig,
    ) -> Result<Self, BackendServiceError> {
        if !root.is_absolute()
            || root
                .components()
                .any(|part| matches!(part, Component::ParentDir))
        {
            return Err(BackendServiceError::Unavailable);
        }
        if config.workspace_id.is_none() {
            // Workspace 未指定の profile は接続時に Host が選ぶ。以後の経路を単純にするため、
            // ここで一度だけ解決して具体的な ID を保持する。
            let connection = QuicConnection::connect(config.clone())?;
            config.workspace_id = Some(connection.workspace_id().clone());
            drop(connection);
        }
        Ok(Self {
            source: Source::Quic {
                root,
                config: Arc::new(config),
            },
        })
    }
    pub fn workspaces(&self) -> Arc<dyn workspace::WorkspaceRepository> {
        Arc::new(crate::workspace::HostWorkspaces::new(self.clone()))
    }
    pub fn documents(&self) -> Arc<dyn document::DocumentConnection> {
        Arc::new(crate::document::HostDocuments::new(self.clone()))
    }
    pub fn workbench(&self) -> Arc<dyn workbench::WorkbenchConnection> {
        Arc::new(crate::workbench::HostWorkbench::new(self.clone()))
    }
    /// Workspace の view state を Session 間で共有する接続。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn session_view(&self) -> Arc<dyn workbench::SessionViewConnection> {
        Arc::new(crate::session_view::HostSessionView::new(self.clone()))
    }
    pub fn git(&self) -> Arc<dyn git::GitConnection> {
        Arc::new(crate::features::HostGit::new(self.clone()))
    }
    pub fn tasks(&self) -> Arc<dyn task::TaskConnection> {
        Arc::new(crate::features::HostTasks::new(self.clone()))
    }
    pub fn processes(&self) -> Arc<dyn process::ProcessConnection> {
        Arc::new(crate::features::HostProcesses::new(self.clone()))
    }
    /// Host が所有する Terminal。Desktop の in-process 接続とリモート接続で共有する。
    pub fn terminals(&self) -> Arc<dyn terminal::TerminalBackend> {
        Arc::new(crate::host_terminals::HostTerminals::new(self.clone()))
    }

    /// Local Host で Web 用の一回限りの招待を発行する。呼び出しは worker で行う。
    pub fn issue_web_invitation(
        &self,
        workspace: WorkspaceId,
    ) -> Result<zeroize::Zeroizing<String>, BackendServiceError> {
        if !matches!(&self.source, Source::Local(_)) {
            return Err(BackendServiceError::Unavailable);
        }
        match self
            .connect_workspace(workspace)?
            .request(RequestBody::HostInvite(client_api::HostInviteRequest {}))?
        {
            ResponseBody::HostInvite(mut response) => {
                Ok(zeroize::Zeroizing::new(std::mem::take(&mut response.token)))
            }
            _ => Err(BackendServiceError::Unavailable),
        }
    }

    /// Local Host の認証済み端末を取得する。呼び出しは worker で行う。
    pub fn managed_devices(
        &self,
        workspace: WorkspaceId,
    ) -> Result<Vec<client_api::HostDevice>, BackendServiceError> {
        if !matches!(&self.source, Source::Local(_)) {
            return Err(BackendServiceError::Unavailable);
        }
        match self
            .connect_workspace(workspace)?
            .request(RequestBody::HostDeviceList(
                client_api::HostDeviceListRequest {},
            ))? {
            ResponseBody::HostDeviceList(response) => Ok(response.devices),
            _ => Err(BackendServiceError::Unavailable),
        }
    }

    /// 端末の資格情報と session を失効し、結果を永続化する。呼び出しは worker で行う。
    pub fn revoke_managed_device(
        &self,
        workspace: WorkspaceId,
        device_id: String,
    ) -> Result<bool, BackendServiceError> {
        if !matches!(&self.source, Source::Local(_)) {
            return Err(BackendServiceError::Unavailable);
        }
        match self
            .connect_workspace(workspace)?
            .request(RequestBody::HostDeviceRevoke(
                client_api::HostDeviceRevokeRequest { device_id },
            ))? {
            ResponseBody::HostDeviceRevoke(response) => Ok(response.revoked),
            _ => Err(BackendServiceError::Unavailable),
        }
    }

    /// Local Host の Web 公開状態を取得する。呼び出しは worker で行う。
    pub fn web_status(
        &self,
        workspace: WorkspaceId,
    ) -> Result<client_api::HostWebStatus, BackendServiceError> {
        self.web_control(
            workspace,
            RequestBody::HostWebStatus(client_api::HostWebStatusRequest {}),
        )
    }

    /// Host の拡張の目録を取得する。呼び出しは worker で行う。
    ///
    /// 返す値は Host の正本を写した宣言であり、Client は表示にだけ使う。
    pub fn extensions(
        &self,
        workspace: WorkspaceId,
    ) -> Result<client_api::HostExtensionsListResponse, BackendServiceError> {
        if let Source::Embedded(host) = &self.source {
            return host.extensions().map_err(BackendServiceError::Connection);
        }
        match self
            .connect_workspace(workspace)?
            .request(RequestBody::HostExtensions(
                client_api::HostExtensionsListRequest {},
            ))? {
            ResponseBody::HostExtensions(response) => Ok(response),
            ResponseBody::Error(error) => Err(BackendServiceError::Connection(
                error
                    .detail
                    .unwrap_or_else(|| error.code.as_str().to_owned()),
            )),
            _ => Err(BackendServiceError::Unavailable),
        }
    }

    /// 拡張の次回起動時の有効状態を保存する。
    pub fn set_extension_enabled(
        &self,
        workspace: WorkspaceId,
        id: String,
        enabled: bool,
    ) -> Result<client_api::HostExtensionSetEnabledResponse, BackendServiceError> {
        if let Source::Embedded(host) = &self.source {
            return match host.set_extension_enabled(&id, enabled) {
                Ok(Some(_)) => Ok(client_api::HostExtensionSetEnabledResponse { id, enabled }),
                Ok(None) => Err(BackendServiceError::Connection(
                    "extension not found".to_owned(),
                )),
                Err(error) => Err(BackendServiceError::Connection(error)),
            };
        }
        let request = client_api::HostExtensionSetEnabledRequest { id, enabled };
        match self
            .connect_workspace(workspace)?
            .request(RequestBody::HostExtensionSetEnabled(request))?
        {
            ResponseBody::HostExtensionSetEnabled(response) => Ok(response),
            ResponseBody::Error(error) => Err(BackendServiceError::Connection(
                error
                    .detail
                    .unwrap_or_else(|| error.code.as_str().to_owned()),
            )),
            _ => Err(BackendServiceError::Unavailable),
        }
    }

    pub fn extension_capabilities(
        &self,
        workspace: WorkspaceId,
        id: String,
    ) -> Result<client_api::HostExtensionCapabilitiesResponse, BackendServiceError> {
        if let Source::Embedded(host) = &self.source {
            return host
                .extension_capabilities(&id)
                .map_err(BackendServiceError::Connection);
        }
        let request = client_api::HostExtensionCapabilitiesRequest { id: id.clone() };
        match self
            .connect_workspace(workspace)?
            .request(RequestBody::HostExtensionCapabilities(request))?
        {
            ResponseBody::HostExtensionCapabilities(response) if response.id == id => Ok(response),
            ResponseBody::Error(error) => Err(BackendServiceError::Connection(
                error
                    .detail
                    .unwrap_or_else(|| error.code.as_str().to_owned()),
            )),
            _ => Err(BackendServiceError::Unavailable),
        }
    }

    pub fn set_extension_capability(
        &self,
        workspace: WorkspaceId,
        request: client_api::HostExtensionSetCapabilityRequest,
    ) -> Result<client_api::HostExtensionSetCapabilityResponse, BackendServiceError> {
        if let Source::Embedded(host) = &self.source {
            return host
                .set_extension_capability(&request)
                .map_err(BackendServiceError::Connection);
        }
        match self
            .connect_workspace(workspace)?
            .request(RequestBody::HostExtensionSetCapability(request.clone()))?
        {
            ResponseBody::HostExtensionSetCapability(response)
                if response.id == request.id
                    && response.manifest_digest == request.manifest_digest
                    && response.capability == request.capability
                    && response.version == request.version
                    && response.approved == request.approved =>
            {
                Ok(response)
            }
            ResponseBody::Error(error) => Err(BackendServiceError::Connection(
                error
                    .detail
                    .unwrap_or_else(|| error.code.as_str().to_owned()),
            )),
            _ => Err(BackendServiceError::Unavailable),
        }
    }

    /// Host 全体の拡張操作権限を使う。呼び出しは worker で行う。
    pub fn dispatch_extension(
        &self,
        workspace: WorkspaceId,
        request: client_api::HostExtensionDispatchRequest,
    ) -> Result<client_api::HostExtensionDispatchResponse, BackendServiceError> {
        self.open_extension_connection(workspace)?.dispatch(request)
    }

    /// 複数操作を同一の認証済み接続で行う。接続切断後の再認証では Session ID が変わる。
    pub fn open_extension_connection(
        &self,
        workspace: WorkspaceId,
    ) -> Result<ExtensionConnection, BackendServiceError> {
        let client = self.connect_workspace(workspace)?;
        let embedded = match &self.source {
            Source::Embedded(host) => Some(host.clone()),
            _ => None,
        };
        let embedded_guard = embedded.as_ref().map(|host| {
            Arc::new(EmbeddedExtensionGuard {
                host: host.clone(),
                session: client.session_id().expect("embedded client has a session"),
                workspace: client.workspace_id().clone(),
            })
        });
        Ok(ExtensionConnection {
            client,
            embedded,
            _embedded_guard: embedded_guard,
        })
    }

    /// Local Host の Web 公開を開始する。呼び出しは worker で行う。
    pub fn start_web(
        &self,
        workspace: WorkspaceId,
        address: String,
        port: u16,
    ) -> Result<client_api::HostWebStatus, BackendServiceError> {
        self.web_control(
            workspace,
            RequestBody::HostWebStart(client_api::HostWebStartRequest { address, port }),
        )
    }

    /// Local Host の Web 公開を停止する。呼び出しは worker で行う。
    pub fn stop_web(
        &self,
        workspace: WorkspaceId,
    ) -> Result<client_api::HostWebStatus, BackendServiceError> {
        self.web_control(
            workspace,
            RequestBody::HostWebStop(client_api::HostWebStopRequest {}),
        )
    }

    fn web_control(
        &self,
        workspace: WorkspaceId,
        body: RequestBody,
    ) -> Result<client_api::HostWebStatus, BackendServiceError> {
        if !matches!(&self.source, Source::Local(_)) {
            return Err(BackendServiceError::Unavailable);
        }
        match self.connect_workspace(workspace)?.request(body)? {
            ResponseBody::HostWebStatus(status)
            | ResponseBody::HostWebStart(status)
            | ResponseBody::HostWebStop(status) => Ok(status),
            ResponseBody::Error(error) => Err(BackendServiceError::Connection(
                error
                    .detail
                    .unwrap_or_else(|| error.code.as_str().to_owned()),
            )),
            _ => Err(BackendServiceError::Unavailable),
        }
    }

    pub fn register_workspace(&self, root: &Path) -> Result<WorkspaceId, BackendServiceError> {
        match &self.source {
            Source::Embedded(host) => host.register_workspace(root),
            Source::Local(hosts) => hosts
                .config(root)
                .and_then(|config| {
                    config
                        .workspace_id
                        .ok_or_else(|| "Workspaceが登録されていません".into())
                })
                .map_err(|error: Box<dyn std::error::Error + Send + Sync>| {
                    BackendServiceError::Connection(error.to_string())
                }),
            Source::Quic {
                root: expected,
                config,
            } if root == expected => config
                .workspace_id
                .clone()
                .ok_or(BackendServiceError::Unavailable),
            _ => Err(BackendServiceError::Unavailable),
        }
    }

    /// 表示用パスから、その接続で認証する Workspace と表示 root を解決する。
    pub fn workspace_for_directory(
        &self,
        directory: &Path,
    ) -> Result<(PathBuf, WorkspaceId), BackendServiceError> {
        let (root, _) = self.directory(directory)?;
        let workspace = self.register_workspace(&root)?;
        Ok((root, workspace))
    }
    pub(crate) fn open_worktree(
        &self,
        workspace: WorkspaceId,
        worktree: editor_core::TaskId,
    ) -> Result<PathBuf, BackendServiceError> {
        let path = match &self.source {
            Source::Embedded(host) => host.service().worktree_path(workspace, worktree)?,
            Source::Local(_) => {
                match self
                    .connect_workspace(workspace)?
                    .request(RequestBody::HostWorktree(worktree))?
                {
                    ResponseBody::HostWorktree(path) => PathBuf::from(path),
                    _ => return Err(BackendServiceError::Unavailable),
                }
            }
            // Remote credentialに管理権限や任意Workspaceへの接続権限を追加しない。
            Source::Quic { .. } => return Err(BackendServiceError::Unavailable),
        };
        self.register_workspace(&path)?;
        Ok(path)
    }
    pub(crate) fn roots(&self) -> Result<Vec<(PathBuf, WorkspaceId)>, BackendServiceError> {
        match &self.source {
            Source::Embedded(host) => Ok(host
                .inner
                .workspaces
                .lock()
                .map_err(|_| BackendServiceError::Unavailable)?
                .iter()
                .map(|(root, id)| (root.clone(), id.clone()))
                .collect()),
            Source::Quic { root, config } => Ok(config
                .workspace_id
                .clone()
                .map(|workspace_id| vec![(root.clone(), workspace_id)])
                .unwrap_or_default()),
            Source::Local(hosts) => hosts
                .roots()
                .map_err(|error| BackendServiceError::Connection(error.to_string())),
        }
    }
    pub(crate) fn root_for(&self, workspace: &WorkspaceId) -> Result<PathBuf, BackendServiceError> {
        self.roots()?
            .into_iter()
            .find(|(_, id)| id == workspace)
            .map(|(root, _)| root)
            .ok_or(BackendServiceError::Unavailable)
    }
    /// in-process Host を持つ接続だけを返す。Terminal のように process を跨がず
    /// 直接 service を使う経路で参照する。
    pub(crate) fn embedded_host(&self) -> Option<&BackendHost> {
        match &self.source {
            Source::Embedded(host) => Some(host),
            Source::Local(_) | Source::Quic { .. } => None,
        }
    }
    pub(crate) fn connect(&self, root: &Path) -> Result<Client, BackendServiceError> {
        self.connect_workspace(self.register_workspace(root)?)
    }
    pub(crate) fn connect_workspace(
        &self,
        workspace: WorkspaceId,
    ) -> Result<Client, BackendServiceError> {
        match &self.source {
            Source::Embedded(host) => host.connect_workspace(workspace).map(Client::Embedded),
            Source::Local(hosts) => QuicConnection::connect(
                hosts
                    .by_id(&workspace)
                    .map_err(|error| BackendServiceError::Connection(error.to_string()))?,
            )
            .map(Client::Quic),
            Source::Quic { config, .. } if config.workspace_id.as_ref() == Some(&workspace) => {
                QuicConnection::connect(config.as_ref().clone()).map(Client::Quic)
            }
            _ => Err(BackendServiceError::Unavailable),
        }
    }
    pub(crate) fn directory(
        &self,
        directory: &Path,
    ) -> Result<(PathBuf, Option<WorkspaceRelativePath>), BackendServiceError> {
        let path = self.normalize_path(directory)?;
        let root = self
            .roots()?
            .into_iter()
            .map(|(root, _)| root)
            .filter(|root| path.starts_with(root))
            .max_by_key(|root| root.components().count())
            .unwrap_or(path.clone());
        let relative = path
            .strip_prefix(&root)
            .map_err(|_| BackendServiceError::Unavailable)?;
        let relative = if relative.as_os_str().is_empty() {
            None
        } else {
            Some(
                WorkspaceRelativePath::from_path(relative)
                    .map_err(|_| BackendServiceError::Unavailable)?,
            )
        };
        Ok((root, relative))
    }
    pub(crate) fn connect_directory(
        &self,
        directory: &Path,
    ) -> Result<(Client, Option<WorkspaceRelativePath>), BackendServiceError> {
        let (root, relative) = self.directory(directory)?;
        Ok((self.connect(&root)?, relative))
    }
    pub(crate) fn normalize_path(&self, path: &Path) -> Result<PathBuf, BackendServiceError> {
        match &self.source {
            Source::Embedded(_) => path
                .canonicalize()
                .map_err(|_| BackendServiceError::Unavailable),
            Source::Local(_) => {
                if let Ok(path) = path.canonicalize() {
                    return Ok(path);
                }
                let path = if path.is_absolute() {
                    path.to_owned()
                } else {
                    std::env::current_dir()
                        .map_err(|_| BackendServiceError::Unavailable)?
                        .join(path)
                };
                if path
                    .components()
                    .any(|part| matches!(part, Component::ParentDir))
                {
                    return Err(BackendServiceError::Unavailable);
                }
                if self.roots()?.iter().any(|(root, _)| path.starts_with(root)) {
                    Ok(path)
                } else {
                    Err(BackendServiceError::Unavailable)
                }
            }
            Source::Quic { root, .. } => {
                let path = if path.is_absolute() {
                    path.to_owned()
                } else {
                    root.join(path)
                };
                if !path.starts_with(root)
                    || path
                        .components()
                        .any(|part| matches!(part, Component::ParentDir))
                {
                    return Err(BackendServiceError::Unavailable);
                }
                Ok(path)
            }
        }
    }
    pub(crate) fn normalize_file(&self, path: &Path) -> Result<PathBuf, BackendServiceError> {
        match &self.source {
            Source::Quic { .. } => self.normalize_path(path),
            Source::Embedded(_) | Source::Local(_) => match path.canonicalize() {
                Ok(path) => Ok(path),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                    let name = path.file_name().ok_or(BackendServiceError::Unavailable)?;
                    let parent = path
                        .parent()
                        .filter(|path| !path.as_os_str().is_empty())
                        .unwrap_or(Path::new("."));
                    Ok(self.normalize_path(parent)?.join(name))
                }
                Err(_) => Err(BackendServiceError::Unavailable),
            },
        }
    }
    pub(crate) fn relocate_document(
        &self,
        source: WorkspaceId,
        destination: WorkspaceId,
        document: client_api::DocumentId,
        revision: client_api::Revision,
        path: WorkspaceRelativePath,
    ) -> Result<(), BackendServiceError> {
        match &self.source {
            Source::Embedded(host) => {
                host.service()
                    .relocate_document(source, destination, document, revision, path)
            }
            Source::Local(_) => {
                let client = self.connect_workspace(source)?;
                match client.request(RequestBody::DocumentRelocate(
                    client_api::DocumentRelocateRequest {
                        document_id: document,
                        destination_workspace: destination,
                        base_revision: revision,
                        path,
                    },
                ))? {
                    ResponseBody::DocumentRelocate(_) => Ok(()),
                    ResponseBody::Error(problem) => Err(BackendServiceError::Rejected(problem)),
                    _ => Err(BackendServiceError::Unavailable),
                }
            }
            Source::Quic { .. } => Err(BackendServiceError::Unavailable),
        }
    }
}

#[cfg(test)]
mod executable_tests {
    use super::*;
    #[test]
    fn host_is_resolved_from_debug_release_and_test_directories() {
        for profile in ["debug", "release"] {
            let output = PathBuf::from("target").join(profile);
            let expected = output.join(format!("lapis-host{}", std::env::consts::EXE_SUFFIX));
            assert_eq!(
                host_executable(&output.join("lapis.exe")).unwrap(),
                expected
            );
            assert_eq!(
                host_executable(&output.join("deps").join("lapis-test.exe")).unwrap(),
                expected
            );
        }
    }
}

#[cfg(test)]
mod remote_namespace_tests {
    use super::*;
    use client_api::{CURRENT_PROTOCOL, ClientId, ClientKind, HelloRequest, ProtocolRange};
    use remote::{QuicAuth, QuicConnectionConfig};
    use rustls::pki_types::CertificateDer;
    use std::net::SocketAddr;
    use zeroize::Zeroizing;

    /// 接続を張らずに Remote 接続の client を組み立てる。
    fn remote_client(root: PathBuf) -> BackendClient {
        let config = QuicConnectionConfig {
            address: SocketAddr::from(([127, 0, 0, 1], 1)),
            server_name: "localhost".to_owned(),
            certificate: CertificateDer::from(vec![0x30, 0x00]),
            hello: HelloRequest {
                protocol: ProtocolRange::exact(CURRENT_PROTOCOL),
                client_id: ClientId::try_new("test-client").unwrap(),
                client_name: "test".to_owned(),
                client_kind: ClientKind::Desktop,
                requested_capabilities: Default::default(),
            },
            workspace_id: Some(WorkspaceId::try_new("workspace-1").unwrap()),
            host_id: None,
            auth: QuicAuth::Oidc(Arc::new(Zeroizing::new("id-token".to_owned()))),
        };
        BackendClient {
            source: Source::Quic {
                root,
                config: Arc::new(config),
            },
        }
    }

    /// Remote の仮想 root の外に出る path は Host へ送られず拒否される。
    #[test]
    fn remote_namespace_rejects_paths_outside_the_virtual_root() {
        let root = std::env::temp_dir().join("lapis-remote-namespace-test");
        let outside = tempfile::tempdir().unwrap();
        let client = remote_client(root.clone());

        assert_eq!(
            client.normalize_path(&root.join("remote.ts")).unwrap(),
            root.join("remote.ts")
        );
        assert!(
            client
                .normalize_path(&root.join("..").join("escape.ts"))
                .is_err(),
            "親ディレクトリへ逃げる path は拒否する"
        );
        assert!(
            client
                .normalize_path(&outside.path().join("file.ts"))
                .is_err(),
            "仮想 root の外の絶対 path は拒否する"
        );
        assert!(
            client
                .normalize_file(&root.join("..").join("x.ts"))
                .is_err()
        );
    }
}
