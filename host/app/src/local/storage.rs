//! Local Host 情報の読み書きと Workspace 登録。

use std::{fs, io::Read, path::Path};

use host_remote::QuicConnection;
use protocol_wire::{HostRegisterRequest, RequestBody, ResponseBody};
use zeroize::Zeroizing;

use super::{Error, Record};

pub(super) fn read_record(path: &Path, key: &str) -> Result<Record, Error> {
    let mut bytes = Zeroizing::new(Vec::new());
    fs::File::open(path)?
        .take(128 * 1024 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > 128 * 1024 {
        return Err("Host情報の上限を超えています".into());
    }
    let plaintext = host_platform::protect(&bytes, key.as_bytes(), true)?;
    Ok(serde_json::from_slice(&plaintext)?)
}

pub(super) fn parse_bootstrap(line: &str) -> Result<Record, Error> {
    if let Some(error) = line.strip_prefix("error: ") {
        return Err(error.trim().to_owned().into());
    }
    Ok(serde_json::from_str(line)?)
}

pub(super) fn register(
    mut config: host_remote::QuicConnectionConfig,
    root: &Path,
) -> Result<host_remote::QuicConnectionConfig, Error> {
    let connection = QuicConnection::connect(config.clone())?;
    let response = connection.request(RequestBody::HostRegister(HostRegisterRequest {
        root: root
            .to_str()
            .ok_or("WorkspaceのpathをUTF-8で表現できません")?
            .to_owned(),
    }))?;
    let ResponseBody::HostRegister(workspace) = response else {
        return Err("HostへのWorkspace登録が拒否されました".into());
    };
    config.workspace_id = Some(workspace.workspace_id);
    Ok(config)
}
