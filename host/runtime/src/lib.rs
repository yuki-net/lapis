//! Desktop と Remote client が共有する Workspace・Document の正規状態。
//!
//! 状態・操作判断・ドメイン値は同じ Runtime の寿命で扱うため、1 crate のモジュール
//! として持つ。

mod client;
mod domain;
mod error;
mod events;
mod operations;
mod resource_guard;
mod service;
mod state;

pub use client::EmbeddedClient;
pub use domain::auth::{DeviceStatus, StoredCredential, StoredDevice};
pub use domain::workbench::{WorkbenchPersistence, WorkbenchStateError, WorkbenchStoreResult};
pub use domain::workspace::{
    FileMetadata, PathSecurityError, WorkspaceEntry, WorkspaceEntryKind, WorkspaceFileBackend,
    WorkspacePathResolver,
};
pub use error::BackendStateError;
pub use events::{BackendEventReceiver, BackendEventSink};
pub use resource_guard::ResourceGuard;
pub use service::{BackendService, BackendServiceError};
pub use state::{BackendSession, BackendState, WorkspaceRegistration};
