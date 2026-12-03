//! 接続開始時のネゴシエーションと認証材料。
//!
//! 接続は常に「Hello → AuthRequired → Auth → Accepted」の 1 本の枠で進む。
//! 認証方式の追加・削除は `AuthMethod` と `AuthProof` の variant だけで行い、
//! Session・要求・イベントの本体は方式を知らない。

use std::{error::Error, fmt};

use crate::{
    EventEnvelope, HelloRequest, HelloResponse, ProtocolError, RequestEnvelope, ResponseEnvelope,
    WorkspaceId,
};
use serde::{Deserialize, Serialize};
use zeroize::Zeroize;

use crate::{CredentialId, InvalidCredentialId};

const SECRET_BYTES: usize = 32;

/// Host が提示する認証方式。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
/// 接続時の認証方式。
pub enum AuthMethod {
    /// 初回ペアリングの招待トークン。
    PairingToken,
    /// 登録済み端末の credential。
    DeviceToken,
    /// OIDC Provider が発行した ID Token。
    Oidc,
}

/// 接続直後に Host が返すネゴシエーション応答。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// Host が要求する認証方式と Host の識別情報の提示。
pub struct AuthRequired {
    pub methods: Vec<AuthMethod>,
    /// Host の永続的な同一性。state directory を持たない Host では省略する。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_id: Option<String>,
    /// 利用者へ表示する Host 名。`host_id` とは別で、表示のためだけに使う。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_name: Option<String>,
    /// ネイティブ Client が OIDC ログインに使う公開設定。
    /// 未設定・旧 Host では省略される。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub oidc: Option<OidcClientConfig>,
}

/// OIDC Provider の公開情報。秘密情報は含めない。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// OIDC Device 承認に必要な Client 設定。
pub struct OidcClientConfig {
    pub issuer: String,
    pub client_id: String,
    pub scopes: Vec<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", content = "payload")]
/// remote transport の Client 送信 message。
pub enum ClientMessage {
    #[serde(rename = "hello")]
    Hello(HelloRequest),
    #[serde(rename = "auth")]
    Auth(AuthRequest),
    #[serde(rename = "request")]
    Request(RequestEnvelope),
}

#[derive(Serialize, Deserialize)]
/// ネゴシエーション要求。認証方式ごとの材料は `auth` が持つ。
pub struct AuthRequest {
    pub hello: HelloRequest,
    /// 未指定の場合は固定先、または Host の primary Workspace を使う。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_id: Option<WorkspaceId>,
    /// Client が保存している Host ID。別 Host の credential を早期に拒否する。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_id: Option<String>,
    pub auth: AuthProof,
}

impl AuthRequest {
    fn new(hello: HelloRequest, workspace_id: Option<WorkspaceId>, auth: AuthProof) -> Self {
        Self {
            hello,
            workspace_id,
            host_id: None,
            auth,
        }
    }

    /// 初回ペアリングの招待トークンで接続する。
    pub fn pairing_token(
        hello: HelloRequest,
        workspace_id: Option<WorkspaceId>,
        token: &[u8; SECRET_BYTES],
    ) -> Self {
        Self::new(hello, workspace_id, AuthProof::pairing_token(token))
    }

    /// 登録済み端末の credential で接続する。
    pub fn device_token(
        hello: HelloRequest,
        workspace_id: Option<WorkspaceId>,
        credential_id: &CredentialId,
        secret: &[u8; SECRET_BYTES],
    ) -> Self {
        Self::new(
            hello,
            workspace_id,
            AuthProof::device_token(credential_id, secret),
        )
    }

    /// OIDC Provider が発行した ID Token で接続する。
    pub fn oidc(hello: HelloRequest, workspace_id: Option<WorkspaceId>, id_token: String) -> Self {
        Self::new(hello, workspace_id, AuthProof::oidc(id_token))
    }

    /// 保存済み credential が発行された Host を表明する。
    pub fn with_host_id(mut self, host_id: Option<String>) -> Self {
        self.host_id = host_id;
        self
    }
}

/// 認証方式ごとの材料。
///
/// 方式の追加はこの enum の variant 追加だけで済ませ、接続と Session の本体は
/// 方式を判別しない。
#[derive(Serialize, Deserialize)]
#[serde(tag = "method", content = "proof", rename_all = "snake_case")]
pub enum AuthProof {
    PairingToken(PairingTokenProof),
    DeviceToken(DeviceTokenProof),
    Oidc(OidcProof),
}

impl AuthProof {
    fn pairing_token(token: &[u8; SECRET_BYTES]) -> Self {
        Self::PairingToken(PairingTokenProof {
            token: SecretHex::encode(token),
        })
    }

    fn device_token(credential_id: &CredentialId, secret: &[u8; SECRET_BYTES]) -> Self {
        Self::DeviceToken(DeviceTokenProof {
            credential_id: credential_id.as_str().to_owned(),
            secret: SecretHex::encode(secret),
        })
    }

    fn oidc(id_token: String) -> Self {
        Self::Oidc(OidcProof { id_token })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(transparent)]
/// 初回ペアリングの招待トークン。
pub struct PairingTokenProof {
    token: SecretHex,
}

impl PairingTokenProof {
    pub fn take_token(&mut self) -> Result<[u8; SECRET_BYTES], InvalidSecretHex> {
        self.token.take_bytes()
    }
}

#[derive(Serialize, Deserialize)]
/// 登録済み端末トークンの材料。
pub struct DeviceTokenProof {
    credential_id: String,
    secret: SecretHex,
}

impl DeviceTokenProof {
    pub fn credential_id(&self) -> Result<CredentialId, InvalidCredentialId> {
        CredentialId::parse(self.credential_id.clone())
    }

    pub fn take_secret(&mut self) -> Result<[u8; SECRET_BYTES], InvalidSecretHex> {
        self.secret.take_bytes()
    }
}

#[derive(Serialize, Deserialize)]
/// OIDC の ID Token。検証は Host が行う。
pub struct OidcProof {
    id_token: String,
}

impl OidcProof {
    pub fn id_token(&self) -> &str {
        &self.id_token
    }
}

impl Drop for OidcProof {
    fn drop(&mut self) {
        self.id_token.zeroize();
    }
}

#[derive(Serialize, Deserialize)]
#[serde(tag = "type", content = "payload")]
/// remote transport の Host 送信 message。
pub enum ServerMessage {
    #[serde(rename = "auth.required")]
    AuthRequired(AuthRequired),
    #[serde(rename = "auth.accepted")]
    Accepted(AcceptedResponse),
    #[serde(rename = "response")]
    Response(ResponseEnvelope),
    #[serde(rename = "event")]
    Event(EventEnvelope),
    #[serde(rename = "error")]
    Error(ProtocolError),
}

/// ネゴシエーション成立の応答。
#[derive(Serialize, Deserialize)]
/// 認証済み Session の提示と、新規発行した端末トークン。
pub struct AcceptedResponse {
    pub hello: HelloResponse,
    /// ペアリングで新しい端末トークンを発行した場合だけ設定する。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub credential: Option<IssuedCredential>,
}

impl AcceptedResponse {
    pub fn new(hello: HelloResponse) -> Self {
        Self {
            hello,
            credential: None,
        }
    }

    pub fn with_credential(mut self, issued: IssuedCredential) -> Self {
        self.credential = Some(issued);
        self
    }
}

/// ペアリングで新しく発行した端末トークン。
#[derive(Serialize, Deserialize)]
pub struct IssuedCredential {
    credential_id: String,
    secret: SecretHex,
}

impl IssuedCredential {
    pub fn new(credential_id: &CredentialId, secret: &[u8; SECRET_BYTES]) -> Self {
        Self {
            credential_id: credential_id.as_str().to_owned(),
            secret: SecretHex::encode(secret),
        }
    }

    pub fn credential_id(&self) -> Result<CredentialId, InvalidCredentialId> {
        CredentialId::parse(self.credential_id.clone())
    }

    pub fn take_secret(&mut self) -> Result<[u8; SECRET_BYTES], InvalidSecretHex> {
        self.secret.take_bytes()
    }
}

#[derive(Serialize, Deserialize)]
#[serde(transparent)]
struct SecretHex(String);

impl SecretHex {
    fn encode(bytes: &[u8; SECRET_BYTES]) -> Self {
        const HEX: &[u8; 16] = b"0123456789abcdef";
        let mut encoded = String::with_capacity(SECRET_BYTES * 2);
        for byte in bytes {
            encoded.push(HEX[(byte >> 4) as usize] as char);
            encoded.push(HEX[(byte & 0x0f) as usize] as char);
        }
        Self(encoded)
    }

    fn take_bytes(&mut self) -> Result<[u8; SECRET_BYTES], InvalidSecretHex> {
        if self.0.len() != SECRET_BYTES * 2 || !self.0.is_ascii() {
            return Err(InvalidSecretHex);
        }
        let mut decoded = [0; SECRET_BYTES];
        for (index, pair) in self.0.as_bytes().chunks_exact(2).enumerate() {
            decoded[index] = (decode_nibble(pair[0])? << 4) | decode_nibble(pair[1])?;
        }
        self.0.zeroize();
        Ok(decoded)
    }
}

impl Drop for SecretHex {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

fn decode_nibble(byte: u8) -> Result<u8, InvalidSecretHex> {
    match byte {
        b'0'..=b'9' => Ok(byte - b'0'),
        b'a'..=b'f' => Ok(byte - b'a' + 10),
        _ => Err(InvalidSecretHex),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// secret が hex として不正。
pub struct InvalidSecretHex;

impl fmt::Display for InvalidSecretHex {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("secret must be 64 lowercase hexadecimal characters")
    }
}

impl Error for InvalidSecretHex {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CURRENT_PROTOCOL, CapabilitySet, ClientId, ClientKind, ProtocolRange};

    fn hello() -> HelloRequest {
        HelloRequest {
            protocol: ProtocolRange::exact(CURRENT_PROTOCOL),
            client_id: ClientId::try_new("mobile-1").unwrap(),
            client_name: "Mobile".to_owned(),
            client_kind: ClientKind::Android,
            requested_capabilities: CapabilitySet::default(),
        }
    }

    #[test]
    fn authentication_secret_round_trips_without_debug_exposure() {
        let credential_id = CredentialId::parse("0123456789abcdef0123456789abcdef").unwrap();
        let request = AuthRequest::device_token(
            hello(),
            Some(WorkspaceId::try_new("workspace-1").unwrap()),
            &credential_id,
            &[0xab; SECRET_BYTES],
        );
        let json = serde_json::to_string(&ClientMessage::Auth(request)).unwrap();
        let mut restored = match serde_json::from_str::<ClientMessage>(&json).unwrap() {
            ClientMessage::Auth(request) => request,
            _ => panic!("expected authentication request"),
        };
        let AuthProof::DeviceToken(proof) = &mut restored.auth else {
            panic!("expected device token");
        };
        assert_eq!(proof.take_secret().unwrap(), [0xab; SECRET_BYTES]);
    }

    #[test]
    fn auth_proof_carries_the_selected_method() {
        let json = serde_json::to_string(&ClientMessage::Auth(AuthRequest::pairing_token(
            hello(),
            None,
            &[0x11; SECRET_BYTES],
        )))
        .unwrap();
        assert!(json.contains(r#""type":"auth""#), "{json}");
        assert!(json.contains(r#""method":"pairing_token""#), "{json}");
        assert!(json.contains(&"11".repeat(SECRET_BYTES)), "{json}");
    }

    #[test]
    fn secret_rejects_non_canonical_hex() {
        let mut uppercase = SecretHex("AB".repeat(SECRET_BYTES));
        let mut short = SecretHex("ab".repeat(SECRET_BYTES - 1));

        assert_eq!(uppercase.take_bytes(), Err(InvalidSecretHex));
        assert_eq!(short.take_bytes(), Err(InvalidSecretHex));
    }
}
