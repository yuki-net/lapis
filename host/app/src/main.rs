use host_app::BackendHost;
use host_platform::CredentialStore;
use host_remote::{
    AuthConfig, AuthPolicy, CredentialLifetime, PairingLifetime, QuicServer, RemoteAuth,
    RemoteLimits, WebSocketServer, tls13_server_config,
};
use std::{
    io::{BufRead, Write},
    sync::{Arc, Mutex},
    time::Duration,
};

mod advertise;
mod certificate;
mod console;
mod options;
#[cfg(test)]
#[path = "main/tests.rs"]
mod tests;

use advertise::resolve_advertise;
use certificate::write_public_certificate;
use console::save_credentials;
use options::Options;

type Error = Box<dyn std::error::Error + Send + Sync>;

/// 実質無期限。Hostの再起動後も同じURLで接続できるようにする。
const CREDENTIAL_LIFETIME_SECONDS: u64 = 100 * 365 * 24 * 60 * 60;
const CREDENTIAL_SAVE_INTERVAL: Duration = Duration::from_secs(5);
const CREDENTIAL_DB: &str = "credentials.sqlite3";

fn main() {
    let arguments = std::env::args_os().collect::<Vec<_>>();
    if arguments
        .get(1)
        .is_some_and(|value| value == "--managed-host")
    {
        let result = arguments
            .get(2)
            .ok_or("Workspaceがありません")
            .map_err(|error| -> Error { error.into() })
            .and_then(|root| {
                let directory = arguments.get(3).ok_or("Hostの状態フォルダがありません")?;
                host_app::run_managed_host(
                    std::path::Path::new(root),
                    std::path::Path::new(directory),
                )
            });
        if result.is_err() {
            std::process::exit(1);
        }
        return;
    }
    if let Err(error) = run() {
        eprintln!("Host: {error}");
        eprintln!(
            "Usage: snowfairy-host --workspace <directory> --certificate <public.der> [--replace-certificate] [--listen <ip:port>] [--advertise <ip:port>] [--state-directory <directory>] [--invitation <file>] [--development-extensions]"
        );
        std::process::exit(1);
    }
}

fn run() -> Result<(), Error> {
    let options = Options::parse(std::env::args_os().skip(1))?;
    let state_directory = options.state_directory.clone();
    // 証明書と秘密鍵は state directory に保存し、再起動しても同じ身元で待ち受ける。
    let identity = host_platform::HostIdentity::load_or_create(state_directory.as_deref())?;
    let host = match options.state_directory {
        Some(directory) if options.development_extensions => {
            BackendHost::start_development_with_state_directory(directory)?
        }
        Some(directory) => BackendHost::start_with_state_directory(directory)?,
        None => BackendHost::start()?,
    };
    let credentials_path = state_directory.map(|directory| directory.join(CREDENTIAL_DB));
    let workspace = host.register_workspace(&options.workspace)?;
    let tls = tls13_server_config(vec![identity.certificate.clone()], identity.key.clone_key())?;
    let mut auth = RemoteAuth::system(
        AuthConfig::new(
            PairingLifetime::new(3600)?,
            CredentialLifetime::new(CREDENTIAL_LIFETIME_SECONDS)?,
        )
        .with_auto_approve_oidc_devices(auto_approve_oidc_devices()),
        AuthPolicy::new(host_app::supported_capabilities()),
    );
    auth.set_workspace_resolver(Arc::new(host.clone()));
    let auth = Arc::new(Mutex::new(auth));
    if let Some(oidc) = host_app::oidc_from_env()? {
        auth.lock()
            .map_err(|_| "authentication unavailable")?
            .enable_oidc(oidc.verifier, oidc.client);
    }
    let mut credential_store = match &credentials_path {
        Some(path) => match CredentialStore::open(path) {
            Ok(store) => {
                let credentials = store.load();
                let devices = store.load_devices();
                match (credentials, devices) {
                    (Ok(records), Ok(devices)) => {
                        let (loaded_credentials, loaded_devices) = {
                            let mut auth = auth.lock().map_err(|_| "authentication unavailable")?;
                            auth.import_credentials(records);
                            let loaded_devices = devices.len();
                            auth.import_devices(devices);
                            (auth.export_credentials().len(), loaded_devices)
                        };
                        println!(
                            "Loaded {loaded_credentials} credential(s) and {loaded_devices} device(s) from {}",
                            path.display()
                        );
                        Some(store)
                    }
                    (Err(error), _) | (_, Err(error)) => {
                        eprintln!("Ignoring invalid auth database: {error}");
                        None
                    }
                }
            }
            Err(error) => {
                eprintln!("Credential database unavailable: {error}");
                None
            }
        },
        None => None,
    };
    auth.lock()
        .map_err(|_| "authentication unavailable")?
        .enable();
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    // Tokioのstdinは取消不能なblocking readを持つため、Ctrl+C時にruntimeの終了を
    // 妨げない専用threadで読む。EOFはClient切断と同様、Host終了の理由にしない。
    let (input_sender, mut input) = tokio::sync::mpsc::channel(16);
    std::thread::Builder::new()
        .name("snowfairy-host-console".to_owned())
        .spawn(move || {
            for line in std::io::stdin().lock().lines() {
                if input_sender.blocking_send(line).is_err() {
                    break;
                }
            }
        })?;
    runtime.block_on(async {
        let limits = RemoteLimits::default();
        let handler = Arc::new(host_app::HostRemoteHandler::new(host.clone()));
        let server = QuicServer::bind(options.listen, tls, auth.clone(), handler.clone(), limits).await?;
        // ブラウザーは同じアドレスの TCP へ WebSocket で直結する。QUIC が port 0 で
        // 決めた port をそのまま使うため、招待の host:port は 1 つで足りる。
        let web = WebSocketServer::bind(server.listening_address()?, auth.clone(), handler, limits).await?;
        // listenに失敗した起動が稼働中Hostの証明書を置き換えない。
        write_public_certificate(&options.certificate, identity.certificate.as_ref(), options.replace_certificate)?;
        let address = resolve_advertise(server.listening_address()?, options.advertise)?;
        println!("address={address} server_name=snowfairy-host workspace={}", workspace.as_str());
        // Desktop用の招待は1回限りのtokenを含むため、起動のたびに作り直す。
        if let Some(path) = &options.invitation {
            let token = auth
                .lock()
                .map_err(|_| "authentication unavailable")?
                .begin_pairing(workspace.clone())?;
            let invitation = host_app::HostInvitation {
                version: 1,
                address,
                server_name: "snowfairy-host".to_owned(),
                certificate: identity.certificate.as_ref().to_vec(),
                workspace_id: workspace.as_str().to_owned(),
                name: options
                    .workspace
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                token: token.secret_bytes().to_vec(),
            };
            host_app::write_invitation_replacing(path, &invitation)?;
            println!("invitation={}", path.display());
        }
        println!("Commands: pair / pair-user / register <directory> / invite <address:port> <new-file.json> / devices / approve <device-id> / revoke-device <device-id> / revoke <credential-id> / ext-install <file.snowfairy> [--disabled] / ext-enable <id> / ext-disable <id> / ext-remove <id> / quit");
        std::io::stdout().flush()?;
        let console = console::Console {
            host: &host,
            workspace: &workspace,
            workspace_root: &options.workspace,
            identity: &identity,
            auth: &auth,
        };
        let mut credential_save = tokio::time::interval(CREDENTIAL_SAVE_INTERVAL);
        credential_save.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut saved_credentials = None;
        let mut input_open = true;
        loop {
            tokio::select! {
                signal = tokio::signal::ctrl_c() => { signal?; break; }
                _ = credential_save.tick() => {
                    save_credentials(
                        credential_store.as_mut(),
                        &auth,
                        &mut saved_credentials,
                    )?;
                }
                line = input.recv(), if input_open => {
                    let Some(line) = line else { input_open = false; continue };
                    let line = line?;
                    if console::handle_command(&console, line.trim())? { break; }
                    std::io::stdout().flush()?;
                }
            }
        }
        save_credentials(
            credential_store.as_mut(),
            &auth,
            &mut saved_credentials,
        )?;
        web.shutdown().await;
        server.shutdown().await;
        // 期限切れのtokenを残すと次回の接続先と誤認するため、正常終了で消す。
        if let Some(path) = &options.invitation {
            let _ = std::fs::remove_file(path);
        }
        Ok::<_, Error>(())
    })
}

fn auto_approve_oidc_devices() -> bool {
    std::env::var("SNOWFAIRY_AUTO_APPROVE_OIDC_DEVICES")
        .is_ok_and(|value| value == "1" || value.eq_ignore_ascii_case("true"))
}
