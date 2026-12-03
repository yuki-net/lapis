//! Remote接続の認証・認可と外部resource境界。

mod auth;
mod authorization;
mod backend_handler;
mod clock;
mod credential;
mod desktop_oidc;
#[cfg(test)]
mod git_event_tests;
mod handler;
mod limits;
mod oidc;
mod pairing;
mod quic;
mod random;
mod rate_limit;
mod secret;
mod server;
mod session;
mod socket;
mod sync_client;
mod tls;
mod webtransport;

pub use auth::{
    AccessError, AuthConfig, AuthConfigError, AuthError, AuthPersistence, AuthPersistenceError,
    AuthPolicy, CredentialLifetime, PairingLifetime, RemoteAuth, StoredCredential, StoredDevice,
    WorkspaceResolver,
};
pub use authorization::{AuthorizationError, SessionGrant};
pub use backend_handler::BackendRemoteHandler;
pub use client_core::{AsyncHostConnection, workbench as async_workbench};
pub use clock::{Clock, SystemClock};
pub use credential::{CredentialHandle, CredentialId, InvalidCredentialId};
pub use desktop_oidc::{DesktopOidcLogin, DesktopOidcSession, login_desktop_oidc};
pub use handler::{
    RemoteEventReceiver, RemoteRequestHandler, RemoteResponseFuture, RemoteSubscriptionError,
    RemoteSubscriptionFuture,
};
pub use host_runtime::{PathSecurityError, WorkspacePathResolver};
pub use limits::{
    AuthenticationTimeout, IdleTimeout, LimitError, MaxConcurrentRequests, MaxFrameSize,
    MaxMessageSize, RemoteLimits, RequestTimeout,
};
pub use oidc::{OidcClaims, OidcConfig, OidcError, OidcVerifier};
pub use pairing::PairingToken;
pub use protocol_wire::{
    AuthMethod, AuthRequired, AuthenticateRequest, ClientMessage, HelloRequest, InvalidSecretHex,
    OidcRequest, PairRequest, PairedResponse, REMOTE_WEBSOCKET_PATH, REMOTE_WEBSOCKET_PROTOCOL,
    ServerMessage,
};
pub use quic::{QUIC_PROTOCOL, QuicClient, QuicServer};
pub use random::{OsRandom, RandomError, RandomSource};
pub use rate_limit::{AuthenticationRateLimit, AuthenticationRateLimitError};
pub use server::{RemoteServer, RemoteServerConfig, RemoteServerError};
pub use session::SharedRemoteAuth;
pub use sync_client::{QuicAuth, QuicConnection, QuicConnectionConfig};
pub use tls::{Tls13ServerConfig, tls13_server_config};
pub use webtransport::SessionError;

pub(crate) fn protocol_error(code: &str) -> ServerMessage {
    let code = protocol_wire::ErrorCode::try_new(code)
        .expect("built-in protocol error code must be valid");
    ServerMessage::Error(protocol_wire::ProtocolError::new(code))
}
