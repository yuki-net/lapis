//! DesktopとMobileが共有する、transport非依存のclient契約。
//!
//! # 命名規則
//!
//! wire の境界を越える message は役割を接尾辞で示す。
//!
//! - `XxxRequest` / `XxxResponse`: 1つの method の要求と応答
//! - `XxxSnapshot`: ある時点の状態の複製
//! - `XxxEvent`: 片方向の状態変化
//!
//! 上記のどれでもない値型（`FileTreeEntry` / `RevisionConflict` / `ClientKind` など）は
//! ドメインの名詞をそのまま使う。境界を越える message に `Result` / `Hello` のような
//! 役割の曖昧な名前を付けない。

mod connection;
mod credential_id;
mod document;
mod envelope;
mod error;
mod event;
mod extensions;
mod files;
mod handshake;
mod host;
mod ids;
mod invite;
mod operations;
mod remote_wire;
mod request;
mod response;
mod revision;
mod search;
mod snapshot;
mod terminal_wire;
mod transport;
mod version;
mod view;
mod workbench;
mod workspace;

pub mod capability;

pub use ::protocol_types::workbench::{WorkspaceDocumentView, WorkspaceView};
pub use ::protocol_types::workspace::{InvalidWorkspacePath, WorkspaceRelativePath};
pub use capability::{CapabilityId, CapabilitySet, InvalidCapabilityId, TooManyCapabilities};
pub use connection::ConnectionState;
pub use credential_id::{CredentialId, InvalidCredentialId};
pub use document::{
    DocumentClaimRequest, DocumentCloseRequest, DocumentCloseResponse, DocumentCommandResponse,
    DocumentCreateRequest, DocumentCreateResponse, DocumentDiscardRequest, DocumentDiscardResponse,
    DocumentEditRequest, DocumentEditResponse, DocumentEncoding, DocumentExternalChange,
    DocumentHistoryRequest, DocumentHistoryResponse, DocumentInspectRequest, DocumentOpenRequest,
    DocumentOpenResponse, DocumentReleaseRequest, DocumentRelocateRequest, DocumentSaveAsRequest,
    DocumentSaveRequest, DocumentSaveResponse, DocumentSnapshot, DocumentTextEdit,
    DocumentTransaction, DocumentUntitledRequest, InvalidDocumentTextEdit,
    InvalidDocumentTransaction,
};
pub use envelope::{EventEnvelope, RequestEnvelope, ResponseEnvelope};
pub use error::{
    CREDENTIAL_EXPIRED, ErrorCode, FORBIDDEN, HOST_MISMATCH, INTERNAL, INVALID_PATH,
    INVALID_REQUEST, InvalidErrorCode, NOT_FOUND, PROTOCOL_ERROR, ProtocolError, RATE_LIMITED,
    REVISION_CONFLICT, RevisionConflict, UNAUTHORIZED, UNSUPPORTED, WORKSPACE_MISMATCH,
    WORKSPACE_UNAVAILABLE,
};
pub use event::EventBody;
pub use extensions::{
    ExtensionEventPayload, ExtensionEventPayloadTooLarge, HostExtension,
    HostExtensionCapabilitiesRequest, HostExtensionCapabilitiesResponse, HostExtensionCapability,
    HostExtensionContributions, HostExtensionDispatchRequest, HostExtensionDispatchResponse,
    HostExtensionEventRequest, HostExtensionEventResponse, HostExtensionSetCapabilityRequest,
    HostExtensionSetCapabilityResponse, HostExtensionSetEnabledRequest,
    HostExtensionSetEnabledResponse, HostExtensionsListRequest, HostExtensionsListResponse,
    MAX_EXTENSION_EVENT_PAYLOAD_BYTES,
};
pub use files::{
    CreateDirectoryRequest, CreateDirectoryResponse, FileTreeEntry, FileTreeKind, FileTreeRequest,
    FileTreeResponse,
};
pub use handshake::{ClientKind, HelloRequest, HelloResponse};
pub use host::{
    HostDevice, HostDeviceListRequest, HostDeviceListResponse, HostDeviceRevokeRequest,
    HostDeviceRevokeResponse, HostInviteRequest, HostInviteResponse,
};
pub use ids::{ClientId, DocumentId, InvalidResourceId, RequestId, SessionId, WorkspaceId};
pub use invite::{
    CERTIFICATE_SHA256_LEN, INVITE_FRAGMENT_PREFIX, INVITE_TOKEN_HEX_LEN, InviteFragment,
};
pub use operations::{WorkspaceOperation, WorkspaceOperationRequest, WorkspaceOperationResponse};
pub use protocol_types::terminal::{
    TerminalDelta, TerminalEvent, TerminalId, TerminalInput, TerminalProfile, TerminalProfileId,
    TerminalProfiles, TerminalScreen, TerminalSize, TerminalSnapshot, TerminalStatus,
};
pub use remote_wire::{
    AuthMethod, AuthRequired, AuthenticateRequest, ClientMessage, InvalidSecretHex,
    OidcClientConfig, OidcRequest, PairRequest, PairedResponse, ServerMessage,
};
pub use request::RequestBody;
pub use response::ResponseBody;
pub use revision::{EventSequence, Revision};
pub use search::{WorkspaceSearchHit, WorkspaceSearchRequest, WorkspaceSearchResponse};
pub use snapshot::{SnapshotReason, SnapshotRequest, SnapshotResponse, WorkspaceSnapshot};
pub use terminal_wire::{TerminalRequest, TerminalResponse};
pub use version::{
    CURRENT_PROTOCOL, InvalidProtocolRange, ProtocolRange, ProtocolVersion, VersionMismatch,
};
pub use view::{
    WorkspaceViewSnapshot, WorkspaceViewSubscribeRequest, WorkspaceViewUnsubscribeRequest,
    WorkspaceViewUnsubscribeResponse, WorkspaceViewUpdateRequest, WorkspaceViewUpdateResponse,
};
pub use workbench::{
    WorkbenchGetRequest, WorkbenchPutRequest, WorkbenchPutResponse, WorkbenchSnapshot,
    encode_workbench_view,
};
pub use workspace::{
    HostRegisterRequest, WorkspaceCloseRequest, WorkspaceCloseResponse, WorkspaceConnectRequest,
    WorkspaceConnectResponse, WorkspaceIdentitySnapshot, WorkspaceListRequest,
    WorkspaceListResponse, WorkspaceSummary,
};

pub use transport::{
    HOST_CONNECTION_VERSION, HostConnection, REMOTE_QUIC_PROTOCOL, REMOTE_WEBSOCKET_PATH,
    REMOTE_WEBSOCKET_PROTOCOL, WEB_PAGE_PORT, WebTransportEndpoint, sha256,
};
#[cfg(not(target_arch = "wasm32"))]
pub use transport::{read_connection, write_connection};
