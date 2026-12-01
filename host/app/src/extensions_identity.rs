//! 起動時に確定する Git 拡張の identity。

use std::collections::BTreeMap;

use extensions_entry::VerifiedPackage;

/// `workspace.git.read` を宣言する package から Git 拡張を 1 つに定める。
///
/// package id は `lapis.git` に固定する。宣言する package が複数ある場合は、
/// Host と Client が別の拡張を叩かないよう起動を失敗させる。
pub(crate) fn git_extension_id(
    packages: &BTreeMap<String, VerifiedPackage>,
) -> Result<Option<String>, String> {
    let mut declaring = packages
        .iter()
        .filter(|(_, package)| {
            package.manifest.capabilities.iter().any(|capability| {
                capability.id.as_str() == crate::extension_capabilities::READ_CAPABILITY
            })
        })
        .map(|(id, _)| id.as_str());
    let first = declaring.next();
    if declaring.next().is_some() {
        return Err(
            "workspace.git.read を宣言する拡張が複数あるため、Git 拡張を特定できません".into(),
        );
    }
    Ok(first
        .filter(|id| *id == crate::extension_capabilities::GIT_EXTENSION_ID)
        .map(str::to_owned))
}
