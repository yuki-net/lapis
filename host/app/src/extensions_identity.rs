//! 起動時に確定する Git 拡張の identity。

use std::collections::BTreeMap;

use extensions_entry::VerifiedPackage;

/// `workspace.git.read` を宣言する package から Git 拡張を 1 つに定める。
///
/// package id は `lapis.git` に固定する。宣言する package が複数あっても Host は
/// 起動を止めず、`lapis.git` を選んで警告する。別の package が同じ能力を宣言して
/// いるだけで Host 全体が起動しなくなる方が困るため。
pub(crate) fn git_extension_id(packages: &BTreeMap<String, VerifiedPackage>) -> Option<String> {
    let declaring = packages
        .iter()
        .filter(|(_, package)| {
            package.manifest.capabilities.iter().any(|capability| {
                capability.id.as_str() == crate::extension_capabilities::READ_CAPABILITY
            })
        })
        .map(|(id, _)| id.as_str())
        .collect::<Vec<_>>();
    choose_git_extension(declaring)
}

/// 宣言した package 群から `lapis.git` を選ぶ。複数宣言時は警告だけ出す。
fn choose_git_extension(declaring: Vec<&str>) -> Option<String> {
    let chosen = declaring
        .iter()
        .find(|id| **id == crate::extension_capabilities::GIT_EXTENSION_ID)?;
    if declaring.len() > 1 {
        eprintln!(
            "workspace.git.read を宣言する拡張が複数あります。{} を使います: {declaring:?}",
            crate::extension_capabilities::GIT_EXTENSION_ID
        );
    }
    Some((*chosen).to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiple_declarations_prefer_the_fixed_git_id() {
        assert_eq!(
            choose_git_extension(vec!["other.git", "lapis.git"]),
            Some("lapis.git".to_owned())
        );
        assert_eq!(
            choose_git_extension(vec!["lapis.git"]),
            Some("lapis.git".to_owned())
        );
        // 固定 id が宣言していなければ、別 id を Git 拡張として扱わない。
        assert_eq!(choose_git_extension(vec!["other.git"]), None);
        assert_eq!(choose_git_extension(vec![]), None);
    }
}
