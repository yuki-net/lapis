pub(super) use super::super::*;
pub(super) use crate::{ExtensionState, ExtensionVersion};

pub(crate) fn id(value: &str) -> ExtensionPackageId {
    ExtensionPackageId::try_new(value).unwrap()
}

pub(crate) fn entry(value: &str, enabled: bool) -> ExtensionEntry {
    ExtensionEntry::new(
        id(value),
        ExtensionVersion::parse("0.1.0").unwrap(),
        ExtensionState::installed(enabled),
    )
}

pub(crate) fn catalog(root: &Path) -> ExtensionCatalog {
    ExtensionCatalog::open(root.join("extensions")).unwrap()
}

pub(crate) fn begin_install(root: &Path, name: &str, previous: Option<ExtensionEntry>) {
    begin(root, &id(name), PendingOperation::Install, previous).unwrap();
}
