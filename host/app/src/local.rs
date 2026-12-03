use crate::HostProfileInfo;
use host_remote::{
    AuthPersistence, AuthPersistenceError, CredentialHandle, CredentialId, QuicAuth,
    QuicConnectionConfig, StoredCredential, StoredDevice,
};
use protocol_wire::*;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    io::{BufRead, Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use zeroize::{Zeroize, Zeroizing};

mod managed;
mod process;
mod storage;
#[cfg(test)]
mod tests;

use process::{host_record_active, private_options};
use storage::{read_record, register};

pub use managed::run_managed_host;

type Error = Box<dyn std::error::Error + Send + Sync>;

#[derive(Serialize, Deserialize)]
pub(super) struct Record {
    pub(super) version: u32,
    pub(super) key: String,
    pub(super) pid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) started_at: Option<String>,
    #[serde(default)]
    pub(super) managed_lease: bool,
    pub(super) address: std::net::SocketAddr,
    pub(super) server_name: String,
    pub(super) label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) host_id: Option<String>,
    pub(super) certificate: Vec<u8>,
    pub(super) workspace: String,
    pub(super) client: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) credential: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) secret: Option<Vec<u8>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) id_token: Option<String>,
}
impl Drop for Record {
    fn drop(&mut self) {
        if let Some(secret) = &mut self.secret {
            secret.zeroize();
        }
        if let Some(id_token) = &mut self.id_token {
            id_token.zeroize();
        }
    }
}
impl Record {
    pub(super) fn config(&self) -> Result<QuicConnectionConfig, Error> {
        if self.version != 1 {
            return Err("Local Host情報が不正です".into());
        }
        let auth = match (&self.id_token, &self.credential, &self.secret) {
            (Some(id_token), None, None) if !id_token.is_empty() => {
                QuicAuth::Oidc(Arc::new(Zeroizing::new(id_token.clone())))
            }
            (None, Some(credential), Some(secret)) if secret.len() == 32 => {
                let mut secret_bytes = [0; 32];
                secret_bytes.copy_from_slice(secret);
                QuicAuth::Credential(Arc::new(CredentialHandle::from_parts(
                    CredentialId::parse(credential)?,
                    &mut secret_bytes,
                )))
            }
            _ => return Err("Host情報の認証方式が不正です".into()),
        };
        Ok(QuicConnectionConfig {
            address: self.address,
            server_name: self.server_name.clone(),
            certificate: self.certificate.clone().into(),
            hello: hello(&self.client)?,
            workspace_id: if self.workspace.trim().is_empty() {
                None
            } else {
                Some(WorkspaceId::try_new(&self.workspace)?)
            },
            host_id: self.host_id.clone(),
            auth,
        })
    }
}
fn hello(client: &str) -> Result<HelloRequest, Error> {
    Ok(HelloRequest {
        protocol: ProtocolRange::exact(CURRENT_PROTOCOL),
        client_id: ClientId::try_new(client)?,
        client_name: protocol_types::app_identity::DESKTOP
            .hello_client_name()
            .to_owned(),
        client_kind: ClientKind::Desktop,
        requested_capabilities: crate::supported_capabilities(),
    })
}
const LOCAL_KEY: &str = "local-v1";

/// managed Host の bootstrap credential は起動ごとに作り直すため保存しない。
struct ManagedAuthPersistence {
    store: Mutex<host_platform::CredentialStore>,
    bootstrap_client: String,
}

impl AuthPersistence for ManagedAuthPersistence {
    fn save(
        &self,
        credentials: &[StoredCredential],
        devices: &[StoredDevice],
    ) -> Result<(), AuthPersistenceError> {
        let credentials = credentials
            .iter()
            .filter(|item| item.client_id != self.bootstrap_client)
            .cloned()
            .collect::<Vec<_>>();
        let devices = devices
            .iter()
            .filter(|item| item.client_id != self.bootstrap_client)
            .cloned()
            .collect::<Vec<_>>();
        self.store
            .lock()
            .map_err(|_| AuthPersistenceError)?
            .replace_auth(&credentials, &devices)
            .map_err(|_| AuthPersistenceError)
    }
}

pub(crate) struct LocalHosts {
    executable: PathBuf,
    directory: PathBuf,
    configs: Mutex<HashMap<PathBuf, QuicConnectionConfig>>,
}
impl LocalHosts {
    pub(crate) fn new(executable: PathBuf, directory: PathBuf) -> Self {
        Self {
            executable,
            directory,
            configs: Mutex::new(HashMap::new()),
        }
    }
    pub(crate) fn roots(&self) -> Result<Vec<(PathBuf, WorkspaceId)>, Error> {
        Ok(self
            .configs
            .lock()
            .map_err(|_| "Host一覧が利用できません")?
            .iter()
            .filter_map(|(root, config)| {
                config
                    .workspace_id
                    .clone()
                    .map(|workspace_id| (root.clone(), workspace_id))
            })
            .collect())
    }
    pub(crate) fn by_id(&self, id: &WorkspaceId) -> Result<QuicConnectionConfig, Error> {
        self.configs
            .lock()
            .map_err(|_| "Host一覧が利用できません")?
            .values()
            .find(|config| config.workspace_id.as_ref() == Some(id))
            .cloned()
            .ok_or_else(|| "Workspaceが登録されていません".into())
    }
    /// 保存済みの Local Host 情報から、UI に表示する Host 名と ID を返す。
    pub(crate) fn info(&self) -> Option<HostProfileInfo> {
        let record =
            read_record(&self.directory.join(format!("{LOCAL_KEY}.host")), LOCAL_KEY).ok()?;
        Some(HostProfileInfo {
            name: record.label.clone(),
            host_id: record.host_id.clone(),
        })
    }
    pub(crate) fn config(&self, root: &Path) -> Result<QuicConnectionConfig, Error> {
        let mut configs = self
            .configs
            .lock()
            .map_err(|_| "Host一覧が利用できません")?;
        if let Some(config) = configs.get(root) {
            return Ok(config.clone());
        }
        let root = root.canonicalize().or_else(|error| {
            if root.is_absolute()
                && !root
                    .components()
                    .any(|part| matches!(part, std::path::Component::ParentDir))
            {
                Ok(root.to_owned())
            } else {
                Err(error)
            }
        })?;
        if let Some(config) = configs.get(&root) {
            return Ok(config.clone());
        }
        fs::create_dir_all(&self.directory)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&self.directory, fs::Permissions::from_mode(0o700))?;
        }
        let key = LOCAL_KEY;
        let lock_path = self.directory.join(format!("{key}.lock"));
        let lock = private_options()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lock_path)?;
        lock.lock()?;
        let record_path = self.directory.join(format!("{key}.host"));
        if record_path.exists() {
            let record = read_record(&record_path, key)?;
            if record.key != key || !record.address.ip().is_loopback() {
                return Err("Host情報がWorkspaceと一致しません".into());
            }
            // 通信失敗だけではHost停止とみなさない。生存中のHostを二重起動しない。
            if host_record_active(&record, &self.directory)? {
                let config = register(record.config()?, &root)?;
                configs.insert(root, config.clone());
                return Ok(config);
            }
        }
        if !root.is_dir() {
            return Err("Workspaceのフォルダが存在しません".into());
        }
        let mut command = std::process::Command::new(&self.executable);
        command
            .arg("--managed-host")
            .arg(&root)
            .arg(&self.directory)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut child = command.spawn()?;
        let pid = child.id();
        let stdout = child
            .stdout
            .take()
            .ok_or("Hostの起動情報を取得できません")?;
        let (sender, receiver) = std::sync::mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("snowfairy-host-bootstrap".to_owned())
            .spawn(move || {
                let mut line = Zeroizing::new(String::new());
                let result = std::io::BufReader::new(stdout)
                    .take(128 * 1024)
                    .read_line(&mut line)
                    .map(|_| line);
                let _ = sender.send(result);
            })?;
        let record = (|| {
            let line = receiver
                .recv_timeout(std::time::Duration::from_secs(30))
                .map_err(|_| "Hostの起動がtimeoutしました")??;
            let record = storage::parse_bootstrap(&line)?;
            if record.pid != pid || record.key != key || !record.address.ip().is_loopback() {
                return Err::<Record, Error>("Hostの起動情報が一致しません".into());
            }
            if !record.managed_lease || !host_record_active(&record, &self.directory)? {
                return Err("Hostのprocess leaseを確認できません".into());
            }
            record.config()?;
            let plaintext = Zeroizing::new(serde_json::to_vec(&record)?);
            let encrypted = host_platform::protect(&plaintext, key.as_bytes(), false)?;
            let mut temp = tempfile::NamedTempFile::new_in(&self.directory)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                temp.as_file()
                    .set_permissions(fs::Permissions::from_mode(0o600))?;
            }
            temp.write_all(&encrypted)?;
            temp.as_file().sync_all()?;
            temp.persist(&record_path)?;
            Ok(record)
        })();
        let record = match record {
            Ok(record) => record,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };
        let config = register(record.config()?, &root)?;
        configs.insert(root, config.clone());
        // ChildのDropは終了要求ではない。HostはDesktop終了後も独立して動作する。
        Ok(config)
    }
}
