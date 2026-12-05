//! 起動時に確定する、resource の path を解決できる拡張の identity。
//!
//! 宣言は `snowfairy.extension.paths` 契約だけを見る。Host は package id を固定しない。

use std::collections::BTreeMap;

use host_extensions_entry::VerifiedPackage;

/// 契約を宣言した package 群から、path 解決の宛先とイベント redaction の対象を決める。
pub(crate) struct PathExtensions {
    /// resource の path 解決に使う package。宣言が無ければ `None`。
    pub(crate) resolver: Option<String>,
    /// 契約を宣言した全 package。イベント redaction はこの全てを対象にする。
    pub(crate) declared: Vec<String>,
}

/// 複数の package が宣言しても Host は起動を止めず、id 順の先頭を解決に使う。
/// redaction は宣言した全 package を対象にするため、別 package が同じ契約を
/// 宣言しても内容は漏れない。
pub(crate) fn path_extensions(packages: &BTreeMap<String, VerifiedPackage>) -> PathExtensions {
    let declared = packages
        .iter()
        .filter(|(_, package)| declares_paths_contract(package))
        .map(|(id, _)| id.clone())
        .collect::<Vec<_>>();
    PathExtensions::new(declared)
}

/// package が path 解決の契約を要求しているか。
pub(crate) fn declares_paths_contract(package: &VerifiedPackage) -> bool {
    package.manifest.requires.iter().any(|requirement| {
        requirement.contract.as_str() == protocol_types::extension_paths::CONTRACT
    })
}

impl PathExtensions {
    fn new(declared: Vec<String>) -> Self {
        let resolver = declared.first().cloned();
        if declared.len() > 1 {
            eprintln!(
                "{} を宣言する拡張が複数あります。path 解決には先頭を使い、イベント redaction は宣言した全 package を対象にします: {declared:?}",
                protocol_types::extension_paths::CONTRACT
            );
        }
        Self { resolver, declared }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn multiple_declarations_keep_every_id_for_redaction() {
        let extensions = PathExtensions::new(vec!["a.paths".to_owned(), "b.paths".to_owned()]);
        assert_eq!(extensions.resolver.as_deref(), Some("a.paths"));
        assert_eq!(extensions.declared, ["a.paths", "b.paths"]);

        let extensions = PathExtensions::new(Vec::new());
        assert_eq!(extensions.resolver, None);
        assert!(extensions.declared.is_empty());
    }
}
