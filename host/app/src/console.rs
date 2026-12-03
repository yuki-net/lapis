//! Host の対話 console。`pair` / `ext-*` などのコマンドを処理する。

use host_app::BackendHost;
use host_platform::{CredentialStore, HostIdentity};
use host_remote::{CredentialId, RemoteAuth};
use zeroize::Zeroizing;

use crate::Error;

pub(super) struct Console<'a> {
    pub(super) host: &'a BackendHost,
    pub(super) workspace: &'a protocol_wire::WorkspaceId,
    pub(super) workspace_root: &'a std::path::Path,
    pub(super) identity: &'a HostIdentity,
    pub(super) auth: &'a std::sync::Mutex<RemoteAuth>,
}

/// 1 行のコマンドを処理する。`true` を返したら console を終了する。
pub(super) fn handle_command(context: &Console<'_>, line: &str) -> Result<bool, Error> {
    if line == "quit" {
        return Ok(true);
    }
    if line == "pair" || line == "pair-user" {
        let mut auth = context
            .auth
            .lock()
            .map_err(|_| "authentication unavailable")?;
        let token = if line == "pair-user" {
            auth.begin_user_session_pairing(context.workspace.clone())?
        } else {
            auth.begin_pairing(context.workspace.clone())?
        };
        drop(auth);
        // 利用者が要求したローカル招待だけを表示し、ログへ自動出力しない。
        let mut invitation = Zeroizing::new(String::with_capacity(64));
        for byte in token.secret_bytes() {
            use std::fmt::Write;
            write!(invitation, "{byte:02x}")?;
        }
        if line == "pair-user" {
            println!(
                "User session pairing token (1 hour, one use): {}",
                invitation.as_str()
            );
        } else {
            println!("Pairing token (1 hour, one use): {}", invitation.as_str());
        }
    } else if let Some(path) = line.strip_prefix("register ") {
        let path = path.trim();
        if path.is_empty() {
            eprintln!("Usage: register <directory>");
        } else {
            match context.host.register_workspace(std::path::Path::new(path)) {
                Ok(id) => println!("workspace={}", id.as_str()),
                Err(_) => eprintln!("Workspaceを登録できません"),
            }
        }
    } else if let Some(input) = line.strip_prefix("invite ") {
        let mut parts = input.splitn(2, char::is_whitespace);
        let address = parts.next().and_then(|value| value.parse().ok());
        let path = parts.next().map(str::trim).filter(|path| !path.is_empty());
        if let (Some(address), Some(path)) = (address, path) {
            let token = context
                .auth
                .lock()
                .map_err(|_| "authentication unavailable")?
                .begin_pairing(context.workspace.clone())?;
            let invitation = host_app::HostInvitation {
                version: 1,
                address,
                server_name: "snowfairy-host".to_owned(),
                certificate: context.identity.certificate.as_ref().to_vec(),
                workspace_id: context.workspace.as_str().to_owned(),
                name: context
                    .workspace_root
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                host_name: host_platform::host_name().to_owned(),
                token: token.secret_bytes().to_vec(),
            };
            match host_app::write_invitation(std::path::Path::new(path), &invitation) {
                Ok(()) => println!(
                    "招待を作成しました（1時間・一回限り）。安全な経路でClientへ渡してください。"
                ),
                Err(_) => {
                    eprintln!("招待ファイルを作成できません。新規ファイルを指定してください。")
                }
            }
        } else {
            eprintln!("Usage: invite <address:port> <new-file.json>");
        }
    } else if let Some(input) = line.strip_prefix("invite-oidc ") {
        let mut parts = input.splitn(2, char::is_whitespace);
        let address = parts.next().and_then(|value| value.parse().ok());
        let path = parts.next().map(str::trim).filter(|path| !path.is_empty());
        if let (Some(address), Some(path)) = (address, path) {
            if !host_app::oidc_configured() {
                eprintln!("OIDC設定がありません（SNOWFAIRY_OIDC_* を設定してください）");
            } else {
                let invitation = host_app::HostInvitation {
                    version: 1,
                    address,
                    server_name: "snowfairy-host".to_owned(),
                    certificate: context.identity.certificate.as_ref().to_vec(),
                    workspace_id: context.workspace.as_str().to_owned(),
                    name: context
                        .workspace_root
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned(),
                    host_name: host_platform::host_name().to_owned(),
                    token: Vec::new(),
                };
                match host_app::write_invitation(std::path::Path::new(path), &invitation) {
                    Ok(()) => println!("OIDC招待を作成しました。IdPアカウントでログインできます。"),
                    Err(_) => {
                        eprintln!("招待ファイルを作成できません。新規ファイルを指定してください。")
                    }
                }
            }
        } else {
            eprintln!("Usage: invite-oidc <address:port> <new-file.json>");
        }
    } else if let Some(id) = line.strip_prefix("revoke ") {
        match CredentialId::parse(id.to_owned()) {
            Ok(id) => println!(
                "revoked={}",
                context
                    .auth
                    .lock()
                    .map_err(|_| "authentication unavailable")?
                    .revoke(&id)
            ),
            Err(_) => eprintln!("Invalid credential ID"),
        }
    } else if line == "devices" {
        let auth = context
            .auth
            .lock()
            .map_err(|_| "authentication unavailable")?;
        let devices = auth.devices();
        if devices.is_empty() {
            println!("No devices");
        } else {
            for device in devices {
                println!(
                    "{} status={:?} client={} name={} kind={}",
                    device.id, device.status, device.client_id, device.name, device.kind
                );
            }
        }
    } else if let Some(id) = line.strip_prefix("approve ") {
        let id = id.trim();
        if id.is_empty() {
            eprintln!("Usage: approve <device-id>");
        } else {
            println!(
                "approved={}",
                context
                    .auth
                    .lock()
                    .map_err(|_| "authentication unavailable")?
                    .approve_device(id)
            );
        }
    } else if let Some(id) = line.strip_prefix("revoke-device ") {
        let id = id.trim();
        if id.is_empty() {
            eprintln!("Usage: revoke-device <device-id>");
        } else {
            println!(
                "revoked={}",
                context
                    .auth
                    .lock()
                    .map_err(|_| "authentication unavailable")?
                    .revoke_device(id)
            );
        }
    } else if let Some(input) = line.strip_prefix("ext-install ") {
        // `ext-install <file.snowfairy> [--disabled]`。読み込んだ宣言は
        // `host.extensions.list` に現れ、有効な拡張は入口の再起動で反映する。
        match parse_ext_install(input) {
            Some((path, enabled)) => {
                match context
                    .host
                    .install_extension(std::path::Path::new(&path), enabled)
                {
                    Ok(outcome) => println!("{}", describe_outcome(&outcome)),
                    Err(error) => eprintln!("拡張を読み込めません: {error}"),
                }
            }
            None => eprintln!("Usage: ext-install <file.snowfairy> [--disabled]"),
        }
    } else if let Some(input) = line.strip_prefix("ext-enable ") {
        let id = input.trim();
        if id.is_empty() {
            eprintln!("Usage: ext-enable <extension-id>");
        } else {
            match context.host.set_extension_enabled(id, true) {
                Ok(Some(registration)) => {
                    println!("enabled={id} registration={registration:?}（入口の再起動で反映）")
                }
                Ok(None) => eprintln!("有効にできない拡張です: {id}"),
                Err(error) => eprintln!("拡張を有効にできません: {error}"),
            }
        }
    } else if let Some(input) = line.strip_prefix("ext-disable ") {
        let id = input.trim();
        if id.is_empty() {
            eprintln!("Usage: ext-disable <extension-id>");
        } else {
            match context.host.set_extension_enabled(id, false) {
                Ok(Some(registration)) => {
                    println!("disabled={id} registration={registration:?}（入口の再起動で反映）")
                }
                Ok(None) => eprintln!("無効にできない拡張です: {id}"),
                Err(error) => eprintln!("拡張を無効にできません: {error}"),
            }
        }
    } else if let Some(input) = line.strip_prefix("ext-remove ") {
        let id = input.trim();
        if id.is_empty() {
            eprintln!("Usage: ext-remove <extension-id>");
        } else {
            match context.host.remove_extension(id) {
                Ok(()) => println!("removed={id}（拡張データは残します）"),
                Err(error) => eprintln!("拡張を取り除けません: {error}"),
            }
        }
    } else {
        eprintln!("Unknown command");
    }
    Ok(false)
}

pub(super) fn save_credentials(
    store: Option<&mut CredentialStore>,
    auth: &std::sync::Mutex<RemoteAuth>,
    last_saved: &mut Option<(Vec<u8>, Vec<u8>)>,
) -> Result<(), Error> {
    let Some(store) = store else {
        return Ok(());
    };
    let (mut credentials, mut devices) = {
        let auth = auth.lock().map_err(|_| "authentication unavailable")?;
        (auth.export_credentials(), auth.export_devices())
    };
    credentials.sort_by(|left, right| left.id.cmp(&right.id));
    devices.sort_by(|left, right| left.id.cmp(&right.id));
    let credential_bytes = serde_json::to_vec(&credentials)?;
    let device_bytes = serde_json::to_vec(&devices)?;
    if last_saved
        .as_ref()
        .is_some_and(|(saved_credentials, saved_devices)| {
            saved_credentials == &credential_bytes && saved_devices == &device_bytes
        })
    {
        return Ok(());
    }
    store.replace_auth(&credentials, &devices)?;
    *last_saved = Some((credential_bytes, device_bytes));
    Ok(())
}

/// `ext-install` の引数を `(path, enabled)` にする。パスが空なら `None`。
///
/// 末尾の独立した `--disabled` だけを option として分離し、残りは空白を含めてそのまま
/// パスとして扱う。`split_whitespace` で分割すると `/tmp/Snowfairy Packages/a.snowfairy` の
/// パスが途中で切れる。`a--disabled.snowfairy` のような語を含むパスを切り落とさないよう、
/// `--disabled` の直前が空白か先頭のときだけ option とみなす。
pub(super) fn parse_ext_install(input: &str) -> Option<(String, bool)> {
    let input = input.trim();
    let (path, enabled) = match input.strip_suffix("--disabled") {
        Some(rest) if rest.is_empty() || rest.ends_with(char::is_whitespace) => {
            (rest.trim(), false)
        }
        _ => (input, true),
    };
    let path = path.trim_matches('"');
    if path.is_empty() {
        return None;
    }
    Some((path.to_owned(), enabled))
}

/// `ext-install` の結果を console 向けの 1 行にする。
pub(super) fn describe_outcome(outcome: &host_extensions_entry::InstallOutcome) -> String {
    match outcome {
        host_extensions_entry::InstallOutcome::Installed {
            id,
            version,
            enabled,
        } => format!(
            "installed={id} version={version} enabled={enabled}（有効なら入口の再起動で反映）"
        ),
        host_extensions_entry::InstallOutcome::Incompatible {
            id,
            version,
            reason,
            kept_previous,
        } => {
            if *kept_previous {
                format!(
                    "incompatible={id} version={version}: {reason}（読み込まず、導入済みの版を残します）"
                )
            } else {
                format!("incompatible={id} version={version}: {reason}（読み込みません）")
            }
        }
    }
}
