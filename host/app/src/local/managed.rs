//! managed Host の起動。Desktop の子プロセスとして loopback だけで待ち受ける。

use std::{
    io::{self, Write},
    path::Path,
    sync::{Arc, Mutex},
};

use crate::BackendHost;
use host_remote::{
    AuthConfig, AuthPolicy, CredentialLifetime, PairingLifetime, RemoteAuth, RemoteLimits,
    RemoteServers, tls13_server_config,
};
use protocol_wire::{CapabilityId, CapabilitySet, ClientId, capability};

use super::process::process_started_at;
use super::{Error, LOCAL_KEY, ManagedAuthPersistence, Record, hello};

/// 親が作った匿名pipeだけへbootstrap情報を返す。secretを引数・ログへ渡さない。
pub fn run_managed_host(root: &Path, directory: &Path) -> Result<(), Error> {
    // Host自身が終了まで所有する。PIDが他ユーザーへ再利用されても、このleaseはOSが解放する。
    let _lease = super::process::HostLease::acquire(directory)?;
    let root = root.canonicalize()?;
    let host = if std::env::var_os("SNOWFAIRY_DEV_BUNDLED_REFRESH").as_deref()
        == Some(std::ffi::OsStr::new("1"))
    {
        BackendHost::start_with_development_bundles(directory.to_owned())?
    } else {
        BackendHost::start_with_state_directory(directory.to_owned())?
    };
    let workspace = host.register_workspace(&root)?;
    let host_id = host.host_id();
    let identity = host_platform::HostIdentity::load_or_create(Some(directory))?;
    let tls = tls13_server_config(vec![identity.certificate.clone()], identity.key.clone_key())?;
    let owner_capabilities =
        CapabilitySet::try_new(crate::supported_capabilities().iter().cloned().chain(
            std::iter::once(CapabilityId::try_new(capability::HOST_MANAGE)?),
        ))?;
    let mut auth = RemoteAuth::system(
        AuthConfig::new(
            PairingLifetime::new(300)?,
            // Local所有者の鍵はOSユーザーとこのHostの寿命に紐付く。
            // Remoteへ配布する招待・credentialの期限とは分ける。
            CredentialLifetime::new(u64::MAX)?,
        )
        // managed Host は OS ユーザーが所有するローカル実行環境なので、
        // 初回の OIDC Device を所有者承認なしで許可する。
        .with_auto_approve_oidc_devices(true),
        AuthPolicy::new(owner_capabilities.clone()),
    );
    let credential_store =
        host_platform::CredentialStore::open(directory.join("managed-auth.sqlite3"))?;
    auth.import_credentials(credential_store.load()?);
    auth.import_devices(credential_store.load_devices()?);
    auth.set_workspace_resolver(Arc::new(host.clone()));
    auth.enable();
    match crate::oidc_from_env() {
        Ok(Some(oidc)) => auth.enable_oidc(oidc.verifier, oidc.client),
        Ok(None) => {}
        Err(error) => {
            eprintln!("OIDC設定エラー: {error}");
            let mut stdout = io::stdout().lock();
            writeln!(stdout, "error: OIDC設定エラー: {error}")?;
            stdout.flush()?;
            return Err(format!("OIDC設定エラー: {error}").into());
        }
    }
    let mut random = [0u8; 16];
    getrandom::fill(&mut random)?;
    let client = format!(
        "desktop-{}",
        random
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    );
    let token = auth.begin_owner_pairing(workspace.clone())?;
    let credential =
        auth.complete_pairing(&token, &ClientId::try_new(&client)?, &owner_capabilities)?;
    auth.ensure_token_device(&hello(&client)?)?;
    auth.set_persistence(Arc::new(ManagedAuthPersistence {
        store: Mutex::new(credential_store),
        bootstrap_client: client.clone(),
    }));
    let auth = Arc::new(Mutex::new(auth));
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(async {
            let limits = RemoteLimits::default();
            // 案内先は待受開始後に確定するため、材料を先に作り bind 後に埋める。
            let invitation = Arc::new(crate::InvitationMaterial::new(
                identity.certificate.as_ref(),
            ));
            let handler = Arc::new(
                crate::HostRemoteHandler::new(host.clone())
                    .with_auth(auth.clone())
                    .with_invitation(invitation.clone()),
            );
            // Web も loopback の同じ port を TCP で待ち受ける。loopback 以外へ公開する
            // 場合は Host を独立起動し、`--listen` で待受アドレスを指定する。
            let servers =
                RemoteServers::bind("127.0.0.1:0".parse()?, tls, auth.clone(), handler, limits)
                    .await?;
            let address = servers.listening_address()?;
            invitation.set_address(address);
            let record = Record {
                version: 1,
                key: LOCAL_KEY.to_owned(),
                pid: std::process::id(),
                started_at: process_started_at(std::process::id()).ok().flatten(),
                managed_lease: true,
                address,
                server_name: invitation.server_name().to_owned(),
                label: root
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                host_id: host_id.clone(),
                certificate: identity.certificate.as_ref().to_vec(),
                workspace: workspace.as_str().to_owned(),
                client,
                credential: Some(credential.id().as_str().to_owned()),
                secret: Some(credential.secret_bytes().to_vec()),
                id_token: None,
            };
            serde_json::to_writer(io::stdout().lock(), &record)?;
            println!();
            io::stdout().flush()?;
            drop(record);
            tokio::signal::ctrl_c().await?;
            servers.shutdown().await;
            Ok::<_, Error>(())
        })
}
