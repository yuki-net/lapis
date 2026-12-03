//! 起動時に確定する Git 拡張の identity。

use std::collections::BTreeMap;

use host_extensions_entry::VerifiedPackage;

/// `workspace.git.read` を宣言する package 群から、worktree 解決の宛先と
/// イベント redaction の対象を決める。
pub(crate) struct GitExtensions {
    /// worktree 解決に使う `snowfairy.git`。宣言が無ければ `None`。
    pub(crate) primary: Option<String>,
    /// `workspace.git.read` を宣言する全 package。イベント redaction はこの全てを対象にする。
    pub(crate) declared: Vec<String>,
}

/// package id は `snowfairy.git` に固定する。宣言する package が複数あっても Host は
/// 起動を止めず、`snowfairy.git` を worktree 解決に選ぶ。redaction は宣言した全 package を
/// 対象にするため、別 package が同じ能力を宣言しても Git イベントは漏れない。
pub(crate) fn git_extensions(packages: &BTreeMap<String, VerifiedPackage>) -> GitExtensions {
    let declared = packages
        .iter()
        .filter(|(_, package)| {
            package.manifest.capabilities.iter().any(|capability| {
                capability.id.as_str() == crate::extension_capabilities::READ_CAPABILITY
            })
        })
        .map(|(id, _)| id.clone())
        .collect::<Vec<_>>();
    GitExtensions::new(declared)
}

impl GitExtensions {
    fn new(declared: Vec<String>) -> Self {
        let primary = declared
            .iter()
            .find(|id| id.as_str() == crate::extension_capabilities::GIT_EXTENSION_ID)
            .cloned();
        if declared.len() > 1 {
            eprintln!(
                "workspace.git.read を宣言する拡張が複数あります。worktree 解決には {} を使い、イベント redaction は宣言した全 package を対象にします: {declared:?}",
                crate::extension_capabilities::GIT_EXTENSION_ID
            );
        }
        Self { primary, declared }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiple_declarations_keep_every_id_for_redaction() {
        let extensions =
            GitExtensions::new(vec!["snowfairy.git".to_owned(), "other.git".to_owned()]);
        assert_eq!(extensions.primary.as_deref(), Some("snowfairy.git"));
        assert_eq!(extensions.declared, ["snowfairy.git", "other.git"]);

        let extensions = GitExtensions::new(vec!["other.git".to_owned()]);
        assert_eq!(extensions.primary, None);
        assert_eq!(extensions.declared, ["other.git"]);

        let extensions = GitExtensions::new(Vec::new());
        assert_eq!(extensions.primary, None);
        assert!(extensions.declared.is_empty());
    }
}
