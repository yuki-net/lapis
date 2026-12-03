use std::{collections::BTreeSet, error::Error, fmt};

use serde::{Deserialize, Serialize};

pub const WORKSPACES: &str = "workspace.list";
/// Hostを起動した所有者だけに与える管理権限。通常のペアリングでは付与しない。
pub const HOST_MANAGE: &str = "host.manage";
pub const WORKSPACES_CONNECT: &str = "workspace.connect";
/// 明示的に発行されたユーザー用credentialだけが、登録済みWorkspaceを切り替えられる。
pub const WORKSPACES_SWITCH: &str = "workspace.switch";
/// ユーザー用接続でHost上のWorkspaceを明示的に登録する。
pub const WORKSPACES_REGISTER: &str = "workspace.register";
pub const WORKSPACE_SYNC: &str = "workspace.sync";
pub const WORKBENCH_WRITE: &str = "workspace.workbench.write";
pub const FILES_READ: &str = "workspace.files.read";
pub const FILES_WRITE: &str = "workspace.files.write";
pub const DOCUMENTS_READ: &str = "workspace.documents.read";
pub const DOCUMENTS_WRITE: &str = "workspace.documents.write";
/// Terminal の開始・操作・終了を Host へ要求する。
pub const WORKSPACE_TERMINAL: &str = "workspace.terminal";
/// Git 拡張の読み取りと、`git.*` イベントの内容を受け取る。
pub const WORKSPACE_GIT_READ: &str = "workspace.git.read";
/// Git 拡張の変更操作を要求する。
pub const WORKSPACE_GIT_WRITE: &str = "workspace.git.write";
/// 導入済み拡張の宣言を読む。有効化・無効化は含まない。
///
/// `host.` を付けないのは、Host 管理権限ではなく、拡張の宣言を表示する通常の
/// Client が要求する読み取りだから。Workspace 限定の pairing でも付与される。
pub const EXTENSIONS_READ: &str = "extensions.read";
/// 拡張の次回起動時の状態だけを変更できる。
pub const EXTENSIONS_MANAGE: &str = "extensions.manage";
/// Host 全体の有効な拡張を操作する。Workspace 限定の読み取り権限とは独立。
pub const EXTENSIONS_EXECUTE: &str = "extensions.execute";

const MAX_CAPABILITY_ID_BYTES: usize = 128;
const MAX_CAPABILITIES: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(transparent)]
/// Host が許可する操作の識別子。
pub struct CapabilityId(String);

impl CapabilityId {
    pub fn try_new(value: impl Into<String>) -> Result<Self, InvalidCapabilityId> {
        let value = value.into();
        if value.trim().is_empty() || value.len() > MAX_CAPABILITY_ID_BYTES {
            return Err(InvalidCapabilityId);
        }
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl<'de> Deserialize<'de> for CapabilityId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        Self::try_new(String::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// capability ID が空、または長すぎる。
pub struct InvalidCapabilityId;

impl fmt::Display for InvalidCapabilityId {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("capability ID must contain 1 to 128 bytes")
    }
}

impl Error for InvalidCapabilityId {}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
/// 順序を持たない capability の集合。
pub struct CapabilitySet(BTreeSet<CapabilityId>);

impl CapabilitySet {
    pub fn try_new(
        values: impl IntoIterator<Item = CapabilityId>,
    ) -> Result<Self, TooManyCapabilities> {
        let values = values.into_iter().collect::<BTreeSet<_>>();
        if values.len() > MAX_CAPABILITIES {
            return Err(TooManyCapabilities);
        }
        Ok(Self(values))
    }

    pub fn contains(&self, capability: &CapabilityId) -> bool {
        self.0.contains(capability)
    }

    pub fn iter(&self) -> impl Iterator<Item = &CapabilityId> {
        self.0.iter()
    }

    pub fn intersection(&self, peer: &Self) -> Self {
        Self(self.0.intersection(&peer.0).cloned().collect())
    }
}

impl<'de> Deserialize<'de> for CapabilitySet {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        Self::try_new(Vec::<CapabilityId>::deserialize(deserializer)?)
            .map_err(serde::de::Error::custom)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
/// capability の数が上限を超えている。
pub struct TooManyCapabilities;

impl fmt::Display for TooManyCapabilities {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("capability set must contain at most 64 values")
    }
}

impl Error for TooManyCapabilities {}

#[cfg(test)]
mod tests {
    use super::*;

    fn capability(value: &str) -> CapabilityId {
        CapabilityId::try_new(value).unwrap()
    }

    #[test]
    fn intersection_only_grants_capabilities_held_by_both_sides() {
        let requested =
            CapabilitySet::try_new([capability(FILES_READ), capability(EXTENSIONS_EXECUTE)])
                .unwrap();
        let allowed =
            CapabilitySet::try_new([capability(FILES_READ), capability(DOCUMENTS_READ)]).unwrap();

        let granted = requested.intersection(&allowed);

        assert!(granted.contains(&capability(FILES_READ)));
        assert!(!granted.contains(&capability(EXTENSIONS_EXECUTE)));
    }

    #[test]
    fn deserialization_rejects_invalid_and_excessive_capabilities() {
        assert!(serde_json::from_str::<CapabilityId>(r#""""#).is_err());
        let json = serde_json::to_string(
            &(0..=MAX_CAPABILITIES)
                .map(|index| format!("capability.{index}"))
                .collect::<Vec<_>>(),
        )
        .unwrap();
        assert!(serde_json::from_str::<CapabilitySet>(&json).is_err());
    }
}
