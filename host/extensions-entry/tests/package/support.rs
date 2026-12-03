pub(super) use ed25519_dalek::{Signer as _, SigningKey};
pub(super) use host_extensions_entry::{
    ContractId, EXTENSION_CONTRACT, ExtensionCatalog, ExtensionEntry, ExtensionLoader,
    ExtensionPackageId, ExtensionState, ExtensionVersion, HOST_EXTENSION_CONTRACT_VERSION,
    HostContracts, InstallOutcome, MANIFEST_NAME, PACKAGE_SCHEMA, PackageError, PackageKind,
    TrustedKeys,
};
pub(super) use serde_json::{Value, json};
pub(super) use std::path::Path;

pub(super) const SEED: [u8; 32] = [11u8; 32];
pub(super) const KEY_ID: &str = "extension-test";

pub(crate) fn public_key() -> String {
    use base64::Engine as _;
    base64::engine::general_purpose::STANDARD
        .encode(SigningKey::from_bytes(&SEED).verifying_key().to_bytes())
}

pub(crate) fn trusted_keys() -> TrustedKeys {
    TrustedKeys::parse(
        format!(r#"{{"schema":1,"keys":{{"{KEY_ID}":"{}"}}}}"#, public_key()).as_bytes(),
    )
    .unwrap()
}

pub(crate) fn loader() -> ExtensionLoader {
    ExtensionLoader::new(trusted_keys(), HostContracts::current())
}

pub(crate) fn host_version() -> String {
    let (major, minor, patch) = HOST_EXTENSION_CONTRACT_VERSION;
    format!("{major}.{minor}.{patch}")
}

pub(crate) fn sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(bytes))
}

pub(crate) fn canonical(value: &Value) -> Vec<u8> {
    // `signature` を除き、key を sort して区切りを詰めた JSON。
    let mut sorted = String::new();
    write_sorted(value, &mut sorted);
    sorted.into_bytes()
}

pub(crate) fn write_sorted(value: &Value, output: &mut String) {
    match value {
        Value::Object(object) => {
            let mut keys: Vec<&String> = object.keys().collect();
            keys.sort_unstable();
            output.push('{');
            for (index, key) in keys.into_iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                output.push_str(&serde_json::to_string(key).unwrap());
                output.push(':');
                write_sorted(&object[key], output);
            }
            output.push('}');
        }
        Value::Array(items) => {
            output.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    output.push(',');
                }
                write_sorted(item, output);
            }
            output.push(']');
        }
        other => output.push_str(&serde_json::to_string(other).unwrap()),
    }
}

/// manifest を組み立てて署名する。`mutate` は署名前に manifest を書き換える。
pub(crate) fn signed_manifest(
    kind: &str,
    id: &str,
    requires: &[(&str, &str, &str)],
    files: &[(&str, &[u8])],
    mutate: impl FnOnce(&mut Value),
) -> Value {
    use base64::Engine as _;
    let mut manifest = json!({
        "schema": PACKAGE_SCHEMA,
        "kind": kind,
        "id": id,
        "version": "0.2.0",
        "requires": requires
            .iter()
            .map(|(contract, minimum, maximum)| json!({
                "contract": contract,
                "minimum": minimum,
                "maximum": maximum,
            }))
            .collect::<Vec<_>>(),
        "files": files
            .iter()
            .map(|(path, bytes)| json!({ "path": path, "sha256": sha256(bytes) }))
            .collect::<Vec<_>>(),
        "key_id": KEY_ID,
    });
    mutate(&mut manifest);
    let signature = SigningKey::from_bytes(&SEED).sign(&canonical(&manifest));
    manifest["signature"] =
        json!(base64::engine::general_purpose::STANDARD.encode(signature.to_bytes()));
    manifest
}

pub(crate) fn extension_manifest(id: &str, requires: &[(&str, &str, &str)]) -> Value {
    let files: &[(&str, &[u8])] = &[("extension.wasm", b"\0asm")];
    signed_manifest("extension", id, requires, files, |_| {})
}

pub(crate) fn write_package(
    directory: &Path,
    name: &str,
    manifest: &Value,
    files: &[(&str, &[u8])],
) -> std::path::PathBuf {
    use std::io::Write as _;
    let path = directory.join(name);
    let mut writer = zip::ZipWriter::new(std::fs::File::create(&path).unwrap());
    let options = zip::write::SimpleFileOptions::default();
    writer.start_file(MANIFEST_NAME, options).unwrap();
    writer
        .write_all(&serde_json::to_vec_pretty(manifest).unwrap())
        .unwrap();
    for (path, bytes) in files {
        writer.start_file(*path, options).unwrap();
        writer.write_all(bytes).unwrap();
    }
    writer.finish().unwrap();
    path
}

pub(crate) fn id(value: &str) -> ExtensionPackageId {
    ExtensionPackageId::try_new(value).unwrap()
}
