use protocol_wire::{
    AuthenticateRequest, CREDENTIAL_EXPIRED, CURRENT_PROTOCOL, CapabilityId, CapabilitySet,
    ClientId, ClientKind, ClientMessage, CredentialId, HOST_MISMATCH, HelloRequest, OidcRequest,
    PairRequest, ProtocolRange, ServerMessage, WORKSPACE_MISMATCH, WORKSPACE_UNAVAILABLE,
    WorkspaceId,
};
use zeroize::Zeroize;

use super::BrowserConnection;

/// ページが保存する credential。secret そのものを含む。
/// Host が永続化する digest だけの `StoredCredential` とは別の概念。
#[derive(serde::Deserialize, serde::Serialize)]
pub struct SavedCredential {
    pub id: String,
    pub secret: String,
    /// 発行元 Host。次回接続時に別 Host を早期に拒否する。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_id: Option<String>,
}

/// 認証まで完了した Web 接続。Host/Workspace の識別子を UI へ渡す。
pub struct WebConnection {
    pub connection: BrowserConnection,
    pub credential: Option<String>,
    pub workspace_id: Option<WorkspaceId>,
    pub host_id: Option<String>,
    pub capabilities: CapabilitySet,
}

/// WebTransport 経由の Client 接続設定。
pub struct WebClientConnectOptions<'a> {
    /// WebTransport の接続先と、信頼する証明書ハッシュ。
    pub endpoint: &'a crate::browser_endpoint::WebTransportEndpoint,
    pub workspace: Option<WorkspaceId>,
    pub client_id: &'a str,
    pub client_name: &'a str,
    pub client_kind: ClientKind,
    pub token: Option<&'a str>,
    pub credential: Option<&'a str>,
    pub id_token: Option<&'a str>,
    pub capabilities: &'a [&'a str],
}

/// WebTransport 経由で Host へ接続し、OIDC / credential / pairing のいずれかで認証を完了する。
///
/// OIDC Token が指定された場合は他の方式へ暗黙にフォールバックしない。
/// `credential` が失敗し `token` もある場合はpairingへフォールバックする。
/// 返り値の `Some` はpairing直後のcredential JSON。
pub async fn connect_web_client(
    options: WebClientConnectOptions<'_>,
) -> Result<WebConnection, String> {
    let WebClientConnectOptions {
        endpoint,
        workspace,
        client_id,
        client_name,
        client_kind,
        token,
        credential,
        id_token,
        capabilities,
    } = options;
    let hello = client_hello(client_id, client_name, client_kind, capabilities)?;
    let can_retry_pair = id_token.is_none() && credential.is_some() && token.is_some();
    let auth = if let Some(id_token) = id_token {
        match workspace.clone() {
            Some(workspace) => ClientMessage::Oidc(OidcRequest::new(
                hello.clone(),
                workspace,
                id_token.to_owned(),
            )),
            None => ClientMessage::Oidc(OidcRequest::new_auto(hello.clone(), id_token.to_owned())),
        }
    } else {
        match credential {
            Some(credential) => {
                let stored: SavedCredential = serde_json::from_str(credential)
                    .map_err(|_| "credentialの形式が不正です".to_owned())?;
                let id = CredentialId::parse(stored.id)
                    .map_err(|_| "credential IDが不正です".to_owned())?;
                let mut secret = decode_hex(&stored.secret)?;
                let request = match workspace.clone() {
                    Some(workspace) => {
                        AuthenticateRequest::new(hello.clone(), workspace, &id, &secret)
                    }
                    None => AuthenticateRequest::new_auto(hello.clone(), &id, &secret),
                }
                .with_host_id(stored.host_id);
                secret.zeroize();
                ClientMessage::Authenticate(request)
            }
            None => {
                let token = token.ok_or_else(|| "pairing tokenが必要です".to_owned())?;
                let mut secret = decode_hex(token)?;
                let request = PairRequest::new(hello.clone(), &secret);
                secret.zeroize();
                ClientMessage::Pair(request)
            }
        }
    };
    let (connection, response) =
        match BrowserConnection::connect_with_hello(endpoint, hello.clone(), auth).await {
            Ok(result) => result,
            Err(_) if can_retry_pair => {
                let token = token.ok_or_else(|| "pairing tokenが必要です".to_owned())?;
                let mut secret = decode_hex(token)?;
                let retry_hello = hello.clone();
                let request = PairRequest::new(hello, &secret);
                secret.zeroize();
                BrowserConnection::connect_with_hello(
                    endpoint,
                    retry_hello,
                    ClientMessage::Pair(request),
                )
                .await?
            }
            Err(error) => return Err(error),
        };
    let (credential, selected_workspace, host_id, capabilities) =
        credential_from_response(response)?;
    Ok(WebConnection {
        connection,
        credential,
        workspace_id: selected_workspace,
        host_id,
        capabilities,
    })
}

fn client_hello(
    client_id: &str,
    client_name: &str,
    client_kind: ClientKind,
    capabilities: &[&str],
) -> Result<HelloRequest, String> {
    let capabilities = capabilities
        .iter()
        .map(|capability| {
            CapabilityId::try_new(*capability).map_err(|_| "capabilityが不正です".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(HelloRequest {
        protocol: ProtocolRange::exact(CURRENT_PROTOCOL),
        client_id: ClientId::try_new(client_id).map_err(|_| "Client IDが不正です".to_owned())?,
        client_name: client_name.to_owned(),
        client_kind,
        requested_capabilities: CapabilitySet::try_new(capabilities)
            .map_err(|_| "capabilityが不正です".to_owned())?,
    })
}

fn credential_from_response(
    response: ServerMessage,
) -> Result<
    (
        Option<String>,
        Option<WorkspaceId>,
        Option<String>,
        CapabilitySet,
    ),
    String,
> {
    match response {
        ServerMessage::Paired(mut paired) => {
            let workspace_id = paired.hello.workspace_id.clone();
            let host_id = paired.hello.host_id.clone();
            let capabilities = paired.hello.granted_capabilities.clone();
            let id = paired
                .credential_id()
                .map_err(|_| "credential IDが不正です".to_owned())?;
            let secret = paired
                .take_secret()
                .map_err(|_| "credential secretが不正です".to_owned())?;
            let stored = SavedCredential {
                id: id.as_str().to_owned(),
                secret: encode_hex(&secret),
                host_id: host_id.clone(),
            };
            Ok((
                Some(
                    serde_json::to_string(&stored)
                        .map_err(|_| "credentialを保存できません".to_owned())?,
                ),
                workspace_id,
                host_id,
                capabilities,
            ))
        }
        ServerMessage::Authenticated(hello) => Ok((
            None,
            hello.workspace_id,
            hello.host_id,
            hello.granted_capabilities,
        )),
        _ => Err("認証応答が不正です".to_owned()),
    }
}

fn encode_hex(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(HEX[(byte >> 4) as usize] as char);
        output.push(HEX[(byte & 0x0f) as usize] as char);
    }
    output
}

fn decode_hex(value: &str) -> Result<[u8; 32], String> {
    let value = value.trim();
    if value.len() != 64 {
        return Err("secretの長さが不正です".to_owned());
    }
    let mut output = [0u8; 32];
    for (index, pair) in value.as_bytes().chunks_exact(2).enumerate() {
        let digit = |byte: u8| match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            _ => None,
        };
        let high = digit(pair[0]).ok_or_else(|| "secretが不正です".to_owned())?;
        let low = digit(pair[1]).ok_or_else(|| "secretが不正です".to_owned())?;
        output[index] = (high << 4) | low;
    }
    Ok(output)
}

pub(super) fn authentication_error(code: &str) -> String {
    match code {
        CREDENTIAL_EXPIRED => {
            "credentialの有効期限が切れています。pairing tokenで再接続してください".to_owned()
        }
        WORKSPACE_MISMATCH => {
            "指定したWorkspaceは、このcredentialの接続先ではありません".to_owned()
        }
        WORKSPACE_UNAVAILABLE => "指定したWorkspaceはHostに登録されていません".to_owned(),
        HOST_MISMATCH => "保存しているcredentialは別のHostのものです".to_owned(),
        other => format!("認証が拒否されました: {other}"),
    }
}
