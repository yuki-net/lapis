//! Workspace・Document・Terminal などの接続 resource を開く。

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use host_remote::{QuicConnection, QuicConnectionConfig};
use host_runtime::BackendServiceError;
use protocol_wire::{RequestBody, ResponseBody, WorkspaceId, WorkspaceRelativePath};

use super::{BackendClient, Client, Source};

impl BackendClient {
    pub fn workspaces(&self) -> Arc<dyn protocol_types::workspace::WorkspaceRepository> {
        Arc::new(crate::workspace::HostWorkspaces::new(self.clone()))
    }
    pub fn documents(&self) -> Arc<dyn protocol_types::document::DocumentConnection> {
        Arc::new(crate::document::HostDocuments::new(self.clone()))
    }
    pub fn workbench(&self) -> Arc<dyn protocol_types::workbench::WorkbenchConnection> {
        Arc::new(crate::workbench::HostWorkbench::new(self.clone()))
    }
    /// Workspace の view state を Session 間で共有する接続。
    #[cfg(not(target_arch = "wasm32"))]
    pub fn session_view(&self) -> Arc<dyn protocol_types::workbench::SessionViewConnection> {
        Arc::new(crate::session_view::HostSessionView::new(self.clone()))
    }
    pub fn processes(&self) -> Arc<dyn protocol_types::process::ProcessConnection> {
        Arc::new(crate::features::HostProcesses::new(self.clone()))
    }
    /// Workspace の event を購読する。拡張の `extension.event` もここへ届く。
    pub fn subscribe_workspace(
        &self,
        workspace: WorkspaceId,
    ) -> Result<host_runtime::BackendEventReceiver, BackendServiceError> {
        self.connect_workspace(workspace)?.subscribe()
    }
    /// Host が所有する Terminal。Desktop の in-process 接続とリモート接続で共有する。
    pub fn terminals(&self) -> Arc<dyn protocol_types::terminal::TerminalBackend> {
        Arc::new(crate::host_terminals::HostTerminals::new(self.clone()))
    }

    /// Local Host の QUIC 接続情報。Web の招待 URL の組み立てに使う。
    /// Local 接続以外では `None`。
    pub fn local_connection(&self, root: &Path) -> Option<QuicConnectionConfig> {
        match &self.source {
            Source::Local(hosts) => hosts.config(root).ok(),
            _ => None,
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
    pub(crate) fn embedded_host(&self) -> Option<&crate::BackendHost> {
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
            .map_err(super::connection_error)
            .map(Client::Quic),
            Source::Quic { config, .. } if config.workspace_id.as_ref() == Some(&workspace) => {
                QuicConnection::connect(config.as_ref().clone())
                    .map_err(super::connection_error)
                    .map(Client::Quic)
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
        document: protocol_wire::DocumentId,
        revision: protocol_wire::Revision,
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
                    protocol_wire::DocumentRelocateRequest {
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
