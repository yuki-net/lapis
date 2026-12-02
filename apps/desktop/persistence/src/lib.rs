//! 永続化の具体実装。機能側の Repository 契約を実装する。

mod conversations;
mod host;
mod settings;
mod storage;
mod workspace;

#[cfg(test)]
mod tests;

pub use conversations::LocalConversationRepository;
pub use host::HostConversationRepository;
pub use settings::LocalUserSettingsRepository;
pub use storage::user_data_directory;
pub use workspace::LocalWorkspaceStateRepository;
