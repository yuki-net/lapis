pub(super) use super::super::*;
pub(super) use host_extensions_entry::{ExtensionEntry, ExtensionState, ExtensionVersion};
pub(super) use std::sync::Mutex;

pub(super) static PTY_TEST_LOCK: Mutex<()> = Mutex::new(());

pub(crate) fn entry(id: &str, enabled: bool) -> ExtensionEntry {
    ExtensionEntry::new(
        ExtensionPackageId::try_new(id).unwrap(),
        ExtensionVersion::parse("0.1.0").unwrap(),
        ExtensionState::installed(enabled),
    )
}
