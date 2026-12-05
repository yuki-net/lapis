use crate::{BackendHost, HostProfileInfo};
use host_remote::{QuicConnection, QuicConnectionConfig};
use host_runtime::{BackendEventReceiver, BackendServiceError, EmbeddedClient};
use protocol_wire::{RequestBody, ResponseBody, SessionId, WorkspaceId};
use std::{
    path::{Component, Path, PathBuf},
    sync::Arc,
};

mod connection;
mod extensions;
pub use extensions::WebInvitation;
#[cfg(test)]
mod tests;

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
    Ok(protocol_types::app_identity::HOST.executable_path(dir))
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
        request: protocol_wire::HostExtensionDispatchRequest,
    ) -> Result<protocol_wire::HostExtensionDispatchResponse, BackendServiceError> {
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
            Self::Quic(client) => client.request(body).map_err(connection_error),
        }
    }
    pub(crate) fn subscribe(&self) -> Result<BackendEventReceiver, BackendServiceError> {
        let receiver = match self {
            Self::Embedded(client) => client.subscribe()?,
            Self::Quic(client) => {
                BackendEventReceiver::from_receiver(client.subscribe().map_err(connection_error)?)
            }
        };
        // 購読を作った接続を receiver と一緒に保持する。Embedded の Client は Drop で
        // Session を切断するため、ここで手放すと receiver が最初から切断済みになる。
        Ok(receiver.keep_alive(self.clone()))
    }
}

fn connection_error(error: host_remote::ClientConnectionError) -> BackendServiceError {
    match error {
        host_remote::ClientConnectionError::Unavailable => BackendServiceError::Unavailable,
        other => BackendServiceError::Connection(other.to_string()),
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
    /// 現在のbinaryと同じディレクトリから `snowfairy-host` を解決し、Local Host を作成する。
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
        Ok(base.join(protocol_types::app_identity::HOST.data_directory_name()))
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
            let connection = QuicConnection::connect(config.clone()).map_err(connection_error)?;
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
}
