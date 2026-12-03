//! Web Client が Host へ要求する capability セット。
//!
//! 操作名は `protocol_wire::capability` の const を正本とし、本番 Web と検証用
//! WebSession は同じ定義を共有する。文字列リテラルを複写しない。

use protocol_wire::capability::{
    DOCUMENTS_READ, DOCUMENTS_WRITE, EXTENSIONS_EXECUTE, EXTENSIONS_MANAGE, EXTENSIONS_READ,
    FILES_READ, FILES_WRITE, WORKBENCH_WRITE, WORKSPACE_GIT_READ, WORKSPACE_SYNC,
    WORKSPACE_TERMINAL, WORKSPACES, WORKSPACES_CONNECT, WORKSPACES_SWITCH,
};

/// Web Client が Host へ要求する capability。
pub const CAPABILITIES: &[&str] = &[
    WORKSPACES,
    WORKSPACES_CONNECT,
    WORKSPACES_SWITCH,
    WORKSPACE_SYNC,
    WORKSPACE_TERMINAL,
    WORKSPACE_GIT_READ,
    WORKBENCH_WRITE,
    DOCUMENTS_READ,
    DOCUMENTS_WRITE,
    FILES_READ,
    FILES_WRITE,
    EXTENSIONS_READ,
    EXTENSIONS_MANAGE,
    EXTENSIONS_EXECUTE,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capabilities_are_unique_and_valid() {
        let mut seen = std::collections::HashSet::new();
        for capability in CAPABILITIES {
            assert!(
                seen.insert(*capability),
                "capability が重複しています: {capability}"
            );
            assert!(protocol_wire::CapabilityId::try_new(*capability).is_ok());
        }
    }

    #[test]
    fn terminal_capability_is_requested_without_management_access() {
        assert!(CAPABILITIES.contains(&WORKSPACE_TERMINAL));
        assert!(!CAPABILITIES.contains(&protocol_wire::capability::HOST_MANAGE));
    }

    #[test]
    fn extension_contributions_are_readable() {
        assert!(CAPABILITIES.contains(&EXTENSIONS_READ));
        assert!(CAPABILITIES.contains(&EXTENSIONS_MANAGE));
        assert!(CAPABILITIES.contains(&EXTENSIONS_EXECUTE));
        assert!(!CAPABILITIES.contains(&protocol_wire::capability::HOST_MANAGE));
    }

    #[test]
    fn git_events_and_reads_are_requested_without_git_writes() {
        assert!(CAPABILITIES.contains(&WORKSPACE_GIT_READ));
        assert!(!CAPABILITIES.contains(&protocol_wire::capability::WORKSPACE_GIT_WRITE));
    }
}
