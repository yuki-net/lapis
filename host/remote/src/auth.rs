use std::{collections::HashMap, error::Error, fmt, marker::PhantomData, sync::Arc};

use host_runtime::DeviceStatus;
pub use host_runtime::{StoredCredential, StoredDevice};
use protocol_wire::{
    AuthMethod, AuthRequired, CapabilityId, CapabilitySet, ClientId, HelloRequest,
    OidcClientConfig, RequestBody, SessionId, WorkspaceId,
};

use crate::{
    authorization::{AuthorizationError, SessionGrant},
    clock::{Clock, SystemClock},
    credential::{CredentialHandle, CredentialId, CredentialRecord},
    oidc::OidcVerifier,
    pairing::{PairingToken, secret_from_token},
    random::{OsRandom, RandomError, RandomSource},
    secret::{SECRET_BYTES, constant_time_digest_matches, digest},
};

const MAX_PENDING_PAIRINGS: usize = 8;
const MAX_CREDENTIALS: usize = 64;
const MAX_DEVICES: usize = 256;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PairingLifetime(u64);

impl PairingLifetime {
    pub fn new(seconds: u64) -> Result<Self, AuthConfigError> {
        NonZeroSeconds::new(seconds).map(|value| Self(value.0))
    }

    fn seconds(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CredentialLifetime(u64);

impl CredentialLifetime {
    pub fn new(seconds: u64) -> Result<Self, AuthConfigError> {
        NonZeroSeconds::new(seconds).map(|value| Self(value.0))
    }

    fn seconds(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct NonZeroSeconds(u64);

impl NonZeroSeconds {
    fn new(seconds: u64) -> Result<Self, AuthConfigError> {
        if seconds == 0 {
            Err(AuthConfigError::ZeroLifetime)
        } else {
            Ok(Self(seconds))
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AuthConfig {
    pub pairing_lifetime: PairingLifetime,
    pub credential_lifetime: CredentialLifetime,
    auto_approve_oidc_devices: bool,
}

impl AuthConfig {
    pub fn new(pairing_lifetime: PairingLifetime, credential_lifetime: CredentialLifetime) -> Self {
        Self {
            pairing_lifetime,
            credential_lifetime,
            auto_approve_oidc_devices: false,
        }
    }

    /// OIDC の新規 Device を Host 所有者の承認なしで許可する。
    pub fn with_auto_approve_oidc_devices(mut self, value: bool) -> Self {
        self.auto_approve_oidc_devices = value;
        self
    }

    pub fn auto_approve_oidc_devices(self) -> bool {
        self.auto_approve_oidc_devices
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AuthPolicy {
    allowed_capabilities: CapabilitySet,
}

impl AuthPolicy {
    pub fn new(allowed_capabilities: CapabilitySet) -> Self {
        Self {
            allowed_capabilities,
        }
    }

    pub fn allowed_capabilities(&self) -> &CapabilitySet {
        &self.allowed_capabilities
    }
}

/// Host が所有する Workspace 登録と Host 同一性を認証層へ提供する。
///
/// Workspace の正本は Host が持つため、認証層は候補を推測せずこの境界に問い合わせる。
pub trait WorkspaceResolver: Send + Sync {
    /// 永続化された Host ID。state directory を持たない Host は `None`。
    fn host_id(&self) -> Option<String>;

    /// 利用者へ表示する Host 名。`host_id` を持たない Host でも表示できる。
    fn host_name(&self) -> Option<String>;

    /// 接続先を指定しなかった Client に提示する primary Workspace。
    fn primary_workspace(&self) -> Option<WorkspaceId>;

    /// 登録済み Workspace かどうか。
    fn contains(&self, workspace_id: &WorkspaceId) -> bool;
}

#[derive(Debug)]
pub enum AuthConfigError {
    ZeroLifetime,
}

impl fmt::Display for AuthConfigError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ZeroLifetime => formatter.write_str("authentication lifetime must be non-zero"),
        }
    }
}

impl Error for AuthConfigError {}

#[derive(Debug)]
pub enum AuthError {
    Disabled,
    PairingUnavailable,
    CredentialUnavailable,
    CredentialBindingMismatch,
    CredentialExpired,
    WorkspaceMismatch,
    WorkspaceUnavailable,
    HostMismatch,
    CapacityReached,
    Random(RandomError),
    OidcUnavailable,
    DeviceApprovalRequired,
    DeviceRevoked,
    PersistenceUnavailable,
}

impl fmt::Display for AuthError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Disabled => formatter.write_str("remote authentication is disabled"),
            Self::PairingUnavailable => formatter.write_str("pairing token is invalid or expired"),
            Self::CredentialUnavailable => formatter.write_str("credential is invalid"),
            Self::CredentialBindingMismatch => {
                formatter.write_str("credential binding does not match")
            }
            Self::CredentialExpired => formatter.write_str("credential has expired"),
            Self::WorkspaceMismatch => {
                formatter.write_str("credential is not valid for this workspace")
            }
            Self::WorkspaceUnavailable => formatter.write_str("workspace is not registered"),
            Self::HostMismatch => formatter.write_str("credential belongs to another host"),
            Self::CapacityReached => formatter.write_str("authentication capacity reached"),
            Self::Random(_) => formatter.write_str("authentication secret generation failed"),
            Self::OidcUnavailable => formatter.write_str("OIDC token is invalid or unavailable"),
            Self::DeviceApprovalRequired => formatter.write_str("device approval is required"),
            Self::DeviceRevoked => formatter.write_str("device has been revoked"),
            Self::PersistenceUnavailable => {
                formatter.write_str("authentication state could not be saved")
            }
        }
    }
}

#[derive(Debug)]
pub enum AccessError {
    Authentication(AuthError),
    Authorization(AuthorizationError),
}

impl fmt::Display for AccessError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Authentication(error) => error.fmt(formatter),
            Self::Authorization(error) => error.fmt(formatter),
        }
    }
}

impl Error for AccessError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Authentication(error) => Some(error),
            Self::Authorization(error) => Some(error),
        }
    }
}

impl Error for AuthError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Random(error) => Some(error),
            _ => None,
        }
    }
}

struct PendingPairing {
    workspace_id: WorkspaceId,
    expires_at: u64,
    scope: PairingScope,
}

#[derive(Clone, Copy)]
enum PairingScope {
    Workspace,
    User,
    Owner,
}

fn kind_label(kind: protocol_wire::ClientKind) -> String {
    format!("{kind:?}").to_lowercase()
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut output = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        output.push(HEX[(byte >> 4) as usize] as char);
        output.push(HEX[(byte & 0x0f) as usize] as char);
    }
    output
}

fn hex_decode(value: &str) -> Option<[u8; SECRET_BYTES]> {
    if value.len() != SECRET_BYTES * 2 {
        return None;
    }
    let mut output = [0u8; SECRET_BYTES];
    for (index, pair) in value.as_bytes().chunks_exact(2).enumerate() {
        let digit = |byte: u8| match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            _ => None,
        };
        output[index] = (digit(pair[0])? << 4) | digit(pair[1])?;
    }
    Some(output)
}

/// Session の所有者。Token credential と OIDC subject を混在させる。
enum SessionOwner {
    Credential(CredentialId),
    Oidc(OidcSession),
}

struct OidcSession {
    subject: String,
    client_id: String,
    workspace_id: WorkspaceId,
    capabilities: CapabilitySet,
    expires_at: u64,
}

/// credential と端末状態を同一 transaction で保存する。
pub trait AuthPersistence: Send + Sync {
    fn save(
        &self,
        credentials: &[StoredCredential],
        devices: &[StoredDevice],
    ) -> Result<(), AuthPersistenceError>;
}

#[derive(Debug)]
pub struct AuthPersistenceError;

/// Pairing、credential、session grantのライフサイクルを所有する認証サービス。
pub struct RemoteAuth<C = SystemClock, R = OsRandom> {
    clock: C,
    random: R,
    config: AuthConfig,
    policy: AuthPolicy,
    oidc: Option<Arc<OidcVerifier>>,
    oidc_client: Option<OidcClientConfig>,
    resolver: Option<Arc<dyn WorkspaceResolver>>,
    enabled: bool,
    pairings: HashMap<[u8; SECRET_BYTES], PendingPairing>,
    credentials: HashMap<CredentialId, CredentialRecord>,
    devices: HashMap<String, StoredDevice>,
    sessions: HashMap<SessionId, SessionOwner>,
    persistence: Option<Arc<dyn AuthPersistence>>,
    _marker: PhantomData<fn() -> SessionGrant>,
}

impl RemoteAuth<SystemClock, OsRandom> {
    pub fn system(config: AuthConfig, policy: AuthPolicy) -> Self {
        Self::new(SystemClock, OsRandom, config, policy)
    }
}

mod access;
mod core;
mod credentials;
mod pairing;
mod session;
#[cfg(test)]
mod tests;
