//! 実行方式に依存しない Terminal セッションの判断。

use protocol_types::terminal::{
    TerminalError, TerminalProfile, TerminalProfileId, TerminalProfiles,
};

/// 実行アダプターが公開された Host 能力へ接続する。
pub trait TerminalHost {
    fn information(&self) -> Result<process_info::Information, String>;
    fn spawn(&self, command: &sessions::SpawnRequest) -> Result<String, String>;
    fn attach(&self, id: &str) -> Result<(), String>;
    fn detach(&self, id: &str) -> Result<(), String>;
    fn write(&self, id: &str, bytes: &[u8]) -> Result<(), String>;
    fn resize(&self, id: &str, size: sessions::Size) -> Result<(), String>;
    fn read(
        &self,
        id: &str,
        offset: u64,
        max_bytes: u32,
        timeout_ms: u32,
    ) -> Result<sessions::Output, String>;
    fn kill(&self, id: &str) -> Result<(), String>;
    fn forget(&self, id: &str) -> Result<(), String>;
}

pub mod process_info {
    #[derive(Clone, Copy)]
    pub enum PtyKind {
        Conpty,
        Posix,
    }
    pub struct Command {
        pub program: String,
        pub arguments: Vec<String>,
    }
    pub struct Information {
        pub pty: PtyKind,
        pub default_shell: Command,
    }
}

pub mod sessions {
    #[derive(Clone, Copy)]
    pub struct Size {
        pub columns: u16,
        pub rows: u16,
    }
    pub struct EnvironmentEntry {
        pub name: String,
        pub value: String,
    }
    pub struct SpawnRequest {
        pub program: String,
        pub arguments: Vec<String>,
        pub environment: Vec<EnvironmentEntry>,
        pub working_directory: String,
        pub initial_size: Size,
    }
    pub struct ExitStatus {
        pub code: Option<i32>,
    }
    pub struct Output {
        pub bytes: Vec<u8>,
        pub next: u64,
        pub lost_before: Option<u64>,
        pub exit: Option<ExitStatus>,
        pub read_error: Option<String>,
        pub write_error: Option<String>,
    }
}

/// 要求された profile を Host が公開したものから解決する。未指定なら既定 profile。
///
/// 未知の ID は Host が公開していない profile として拒否する。既定 profile が
/// 未設定、または一覧に存在しない場合は `None` を返し、呼び出し側が起動可否を決める。
pub fn resolve_profile<'a>(
    profiles: &'a TerminalProfiles,
    requested: Option<&TerminalProfileId>,
) -> Result<Option<&'a TerminalProfile>, TerminalError> {
    match requested {
        Some(id) => profiles.find(id).map(Some).ok_or_else(|| {
            TerminalError::new(format!(
                "Terminal profile が見つかりません: {}",
                id.as_str()
            ))
        }),
        None => Ok(profiles.default.as_ref().and_then(|id| profiles.find(id))),
    }
}

#[cfg(test)]
mod legacy;
#[cfg(test)]
mod tests;
