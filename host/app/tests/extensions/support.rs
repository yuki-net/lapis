use host_extensions_entry::{ExtensionEntry, ExtensionPackageId, ExtensionState, ExtensionVersion};

pub(super) fn entry(id: &str, enabled: bool) -> ExtensionEntry {
    ExtensionEntry::new(
        ExtensionPackageId::try_new(id).unwrap(),
        ExtensionVersion::parse("0.2.0").unwrap(),
        ExtensionState::installed(enabled),
    )
}

/// 署名済みの `.snowfairy` package を作る。repository の署名鍵は持たないため、Host の
/// 読み込み経路のうち目録・配置だけを確かめるときに使う。
pub(super) fn write_package(
    directory: &std::path::Path,
    files: &[(&str, &[u8])],
    manifest: &serde_json::Value,
) -> std::path::PathBuf {
    use std::io::Write as _;
    let path = directory.join("package.snowfairy");
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file("manifest.json", options).unwrap();
    writer
        .write_all(&serde_json::to_vec(manifest).unwrap())
        .unwrap();
    for (name, bytes) in files {
        writer.start_file(*name, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap();
    path
}
