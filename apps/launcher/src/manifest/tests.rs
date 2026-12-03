use super::fixtures;
use super::*;

fn fixture_manifest() -> Vec<u8> {
    std::fs::read(fixtures::directory("distribution").join(MANIFEST_NAME)).expect("manifest")
}

#[test]
fn repository_registry_is_usable() {
    let keys = TrustedKeys::repository().expect("repository registry");
    assert!(!keys.0.is_empty());
}

#[test]
fn python_signed_distribution_is_verified() {
    let distribution = verify_distribution(&fixtures::directory("distribution"), &fixtures::keys())
        .expect("fixture distribution verifies");
    assert_eq!(distribution.manifest.version, "0.1.0-alpha.1");
    assert!(!distribution.manifest.breaking);
    assert!(distribution.packages.contains_key("windows-x86_64"));
}

#[test]
fn canonical_bytes_match_python_json() {
    let raw = fixture_manifest();
    let value: Value = serde_json::from_slice(&raw).expect("fixture json");
    let mut payload = value.as_object().expect("object").clone();
    payload.remove("signature");
    let canonical = canonical(&Value::Object(payload)).expect("canonical");
    let expected = std::fs::read(fixtures::directory("canonical-manifest.json"))
        .expect("python が署名した正規化 bytes");
    assert_eq!(canonical, expected);
}

#[test]
fn embedded_registry_matches_the_repository_file() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join("tools/release/trusted-keys.json");
    let raw = std::fs::read(path).expect("repository registry");
    let keys = TrustedKeys::parse(&raw).expect("repository registry parses");
    let embedded = TrustedKeys::repository().expect("embedded registry");
    assert_eq!(
        keys.0.keys().collect::<Vec<_>>(),
        embedded.0.keys().collect::<Vec<_>>()
    );
}

#[test]
fn tampered_manifest_is_rejected() {
    let directory = tempfile::tempdir().expect("temp");
    fixtures::copy("distribution", directory.path());
    let manifest = directory.path().join(MANIFEST_NAME);
    let text = std::fs::read_to_string(&manifest).expect("manifest");
    std::fs::write(
        &manifest,
        text.replace("\"breaking\": false", "\"breaking\": true"),
    )
    .expect("tamper");
    assert!(verify_distribution(directory.path(), &fixtures::keys()).is_err());
}

#[test]
fn unknown_key_is_rejected() {
    let keys = TrustedKeys::repository().expect("repository registry");
    assert!(verify_distribution(&fixtures::directory("distribution"), &keys).is_err());
}

#[test]
fn tampered_package_is_rejected() {
    let directory = tempfile::tempdir().expect("temp");
    fixtures::copy("distribution", directory.path());
    let package = directory
        .path()
        .join("lapis-0.1.0-alpha.1-windows-x86_64.zip");
    let mut bytes = std::fs::read(&package).expect("package");
    let last = bytes.len() - 1;
    bytes[last] ^= 0xff;
    std::fs::write(&package, bytes).expect("tamper");
    assert!(verify_distribution(directory.path(), &fixtures::keys()).is_err());
}

#[test]
fn schema_true_is_not_accepted_as_one() {
    let raw = br#"{"schema":true,"version":"0.1.0","breaking":false,"notes_url":"https://example.invalid","generated_at":"x","key_id":"k","assets":{"windows-x86_64":{"source":"a.zip","sha256":"0000000000000000000000000000000000000000000000000000000000000000"}},"signature":"x"}"#;
    assert!(parse(raw).is_err());
}

#[test]
fn unknown_and_missing_fields_are_rejected() {
    let raw = fixture_manifest();
    let mut value: Value = serde_json::from_slice(&raw).expect("json");
    value["extra"] = Value::Bool(true);
    assert!(parse(&serde_json::to_vec(&value).expect("json")).is_err());
    let mut value: Value = serde_json::from_slice(&raw).expect("json");
    value.as_object_mut().expect("object").remove("breaking");
    assert!(parse(&serde_json::to_vec(&value).expect("json")).is_err());
}

#[test]
fn source_must_be_a_file_next_to_the_manifest() {
    for source in [
        "https://example.invalid/a.zip",
        "/a.zip",
        "a\\b.zip",
        "../a.zip",
        "nested/a.zip",
        "C:/a.zip",
    ] {
        assert!(validate_source(source).is_err(), "{source}");
    }
    assert!(validate_source("snowfairy-0.1.0-windows-x86_64.zip").is_ok());
}

#[test]
fn version_pattern_follows_the_release_schema() {
    for version in ["0.1.0", "0.1.0-alpha.1", "1.0.0.beta", "12.3"] {
        assert!(validate_version(version).is_ok(), "{version}");
    }
    for version in ["", "v0.1.0", "0.1..0", "0.1.0-", "-0.1.0"] {
        assert!(validate_version(version).is_err(), "{version}");
    }
}

#[test]
fn weak_public_keys_are_rejected() {
    // 恒等元の encoding。
    let registry =
        br#"{"schema":1,"keys":{"weak":"AQAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA="}}"#;
    assert!(TrustedKeys::parse(registry).is_err());
}

#[test]
fn registry_shape_is_checked() {
    assert!(TrustedKeys::parse(br#"{"schema":1,"keys":{},"extra":true}"#).is_err());
    assert!(TrustedKeys::parse(br#"{"schema":2,"keys":{}}"#).is_err());
    assert!(TrustedKeys::parse(br#"{"schema":1,"keys":{"k":"not base64"}}"#).is_err());
}
