use super::archive::validate_member_path;
use super::*;

pub(super) fn parse_manifest(
    raw: &[u8],
    keys: &TrustedKeys,
    allow_unsigned: bool,
) -> Result<PackageManifest, PackageError> {
    let value: Value = serde_json::from_slice(raw)
        .map_err(|error| PackageError::Malformed(format!("manifest が JSON でない: {error}")))?;
    let object = value
        .as_object()
        .ok_or_else(|| PackageError::Malformed("manifest が object でない".to_owned()))?;
    let unsigned = !object.contains_key("key_id") && !object.contains_key("signature");
    let schema = object.get("schema").and_then(Value::as_i64);
    if !matches!(schema, Some(PACKAGE_SCHEMA | CAPABILITY_PACKAGE_SCHEMA)) {
        return Err(PackageError::Malformed(format!(
            "未対応の schema: {}",
            object.get("schema").unwrap_or(&Value::Null)
        )));
    }
    let mut required = if unsigned && allow_unsigned {
        MANIFEST_FIELDS[..6].to_vec()
    } else {
        MANIFEST_FIELDS.to_vec()
    };
    if schema == Some(CAPABILITY_PACKAGE_SCHEMA) {
        required.push("capabilities");
    }
    let mut allowed = required.clone();
    allowed.extend(OPTIONAL_MANIFEST_FIELDS);
    reject_unknown_and_missing(object, &required, &allowed, "manifest")?;
    if !unsigned || !allow_unsigned {
        let key_id = object["key_id"]
            .as_str()
            .filter(|value| !value.is_empty())
            .ok_or_else(|| PackageError::Malformed("key_id が空".to_owned()))?;
        let signature = object["signature"]
            .as_str()
            .ok_or_else(|| PackageError::Malformed("signature が文字列でない".to_owned()))?;
        let mut payload = object.clone();
        payload.remove("signature");
        crate::signature::verify_signature(keys, key_id, signature, &Value::Object(payload))
            .map_err(PackageError::Signature)?;
    }

    let kind = object["kind"]
        .as_str()
        .and_then(PackageKind::parse)
        .ok_or_else(|| PackageError::Malformed("kind が extension / host でない".to_owned()))?;
    let id: ExtensionPackageId = serde_json::from_value(object["id"].clone())
        .map_err(|error| PackageError::Malformed(format!("id が不正: {error}")))?;
    let version: ExtensionVersion = serde_json::from_value(object["version"].clone())
        .map_err(|error| PackageError::Malformed(format!("version が不正: {error}")))?;
    let requires = parse_requirements(&object["requires"])?;
    let capabilities = if schema == Some(CAPABILITY_PACKAGE_SCHEMA) {
        parse_capabilities(&object["capabilities"])?
    } else {
        Vec::new()
    };
    let bundled = match object.get("bundled") {
        None | Some(Value::Bool(false)) => false,
        Some(Value::Bool(true)) => true,
        Some(_) => {
            return Err(PackageError::Malformed("bundled は bool が必要です".into()));
        }
    };
    let dispatch = match object.get("dispatch") {
        None => None,
        Some(value) => Some(parse_dispatch(value)?),
    };
    let files = parse_files(&object["files"])?;
    Ok(PackageManifest {
        kind,
        id,
        version,
        requires,
        capabilities,
        bundled,
        dispatch,
        files,
    })
}

/// dispatch 操作ごとの能力と、Host が実行前に予約する resource の宣言。
fn parse_dispatch(value: &Value) -> Result<PackageDispatchPolicy, PackageError> {
    let object = value
        .as_object()
        .ok_or_else(|| PackageError::Malformed("dispatch は object が必要です".into()))?;
    let allowed = [
        "operations",
        "payload_capabilities",
        "default",
        "resource_fields",
        "manage_operations",
    ];
    reject_unknown_and_missing(object, &[], &allowed, "dispatch")?;
    let operation = |value: &Value, field: &str| -> Result<String, PackageError> {
        value
            .as_str()
            .filter(|value| valid_operation(value))
            .map(str::to_owned)
            .ok_or_else(|| PackageError::Malformed(format!("dispatch の {field} が不正です")))
    };
    let mut operations = BTreeMap::new();
    if let Some(entries) = object.get("operations") {
        let entries = entries
            .as_object()
            .filter(|entries| entries.len() <= 128)
            .ok_or_else(|| {
                PackageError::Malformed(
                    "dispatch.operations は 128 件以下の object が必要です".into(),
                )
            })?;
        for (key, value) in entries {
            if !valid_operation(key) {
                return Err(PackageError::Malformed(
                    "dispatch の操作名が不正です".into(),
                ));
            }
            let capability = value
                .as_str()
                .filter(|value| !value.is_empty())
                .ok_or_else(|| PackageError::Malformed("dispatch の能力 ID が不正です".into()))?;
            operations.insert(key.clone(), capability.to_owned());
        }
    }
    let mut payload_capabilities = Vec::new();
    if let Some(entries) = object.get("payload_capabilities") {
        let entries = entries
            .as_array()
            .filter(|entries| entries.len() <= 64)
            .ok_or_else(|| {
                PackageError::Malformed(
                    "dispatch.payload_capabilities は 64 件以下の配列が必要です".into(),
                )
            })?;
        for entry in entries {
            let entry = entry.as_object().ok_or_else(|| {
                PackageError::Malformed("payload_capability は object が必要です".into())
            })?;
            let fields = ["operation", "pointer", "values", "capability"];
            reject_unknown_and_missing(entry, &fields, &fields, "payload_capability")?;
            let pointer = entry["pointer"]
                .as_str()
                .filter(|value| value.starts_with('/') && value.len() <= 128)
                .ok_or_else(|| {
                    PackageError::Malformed("payload_capability の pointer が不正です".into())
                })?;
            let values = entry["values"]
                .as_array()
                .filter(|values| !values.is_empty() && values.len() <= 32)
                .ok_or_else(|| {
                    PackageError::Malformed("payload_capability の values が不正です".into())
                })?
                .iter()
                .map(|value| {
                    value.as_str().map(str::to_owned).ok_or_else(|| {
                        PackageError::Malformed("payload_capability の values が不正です".into())
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            let capability = entry["capability"]
                .as_str()
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    PackageError::Malformed("payload_capability の能力 ID が不正です".into())
                })?;
            payload_capabilities.push(PayloadCapability {
                operation: operation(&entry["operation"], "operation")?,
                pointer: pointer.to_owned(),
                values,
                capability: capability.to_owned(),
            });
        }
    }
    let default = match object.get("default") {
        None => None,
        Some(value) => Some(
            value
                .as_str()
                .filter(|value| !value.is_empty())
                .ok_or_else(|| PackageError::Malformed("dispatch.default が不正です".into()))?
                .to_owned(),
        ),
    };
    let mut resource_fields = BTreeMap::new();
    if let Some(entries) = object.get("resource_fields") {
        let entries = entries
            .as_object()
            .filter(|entries| entries.len() <= 64)
            .ok_or_else(|| {
                PackageError::Malformed(
                    "dispatch.resource_fields は 64 件以下の object が必要です".into(),
                )
            })?;
        for (key, value) in entries {
            if !valid_operation(key) {
                return Err(PackageError::Malformed(
                    "dispatch の操作名が不正です".into(),
                ));
            }
            let field = value
                .as_str()
                .filter(|value| !value.is_empty() && value.len() <= 64)
                .ok_or_else(|| {
                    PackageError::Malformed("dispatch の resource field が不正です".into())
                })?;
            resource_fields.insert(key.clone(), field.to_owned());
        }
    }
    let mut manage_operations = Vec::new();
    if let Some(entries) = object.get("manage_operations") {
        let entries = entries
            .as_array()
            .filter(|entries| entries.len() <= 128)
            .ok_or_else(|| {
                PackageError::Malformed(
                    "dispatch.manage_operations は 128 件以下の配列が必要です".into(),
                )
            })?;
        for entry in entries {
            let name = operation(entry, "manage_operations")?;
            if manage_operations.contains(&name) {
                return Err(PackageError::Malformed(
                    "dispatch.manage_operations が重複しています".into(),
                ));
            }
            manage_operations.push(name);
        }
    }
    Ok(PackageDispatchPolicy {
        operations,
        payload_capabilities,
        default,
        resource_fields,
        manage_operations,
    })
}

/// 操作名は拡張が自由に決める。記号と長さだけを制限する。
fn valid_operation(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
}

fn parse_capabilities(value: &Value) -> Result<Vec<PackageCapability>, PackageError> {
    let entries = value
        .as_array()
        .filter(|entries| entries.len() <= 64)
        .ok_or_else(|| {
            PackageError::Malformed("capabilities は 64 件以下の配列が必要です".into())
        })?;
    let mut capabilities = Vec::with_capacity(entries.len());
    for entry in entries {
        let object = entry
            .as_object()
            .ok_or_else(|| PackageError::Malformed("capability は object が必要です".into()))?;
        reject_unknown_and_missing(object, &["id", "version"], &["id", "version"], "capability")?;
        let id: crate::ContractId =
            serde_json::from_value(object["id"].clone()).map_err(|error| {
                PackageError::Malformed(format!("capability ID が不正です: {error}"))
            })?;
        let raw_version = object["version"]
            .as_str()
            .ok_or_else(|| PackageError::Malformed("capability version が不正です".into()))?;
        let version = semver::Version::parse(raw_version).map_err(|error| {
            PackageError::Malformed(format!("capability version が不正です: {error}"))
        })?;
        if version.to_string() != raw_version
            || !version.pre.is_empty()
            || !version.build.is_empty()
            || version.major == 0
        {
            return Err(PackageError::Malformed(
                "capability version は正式な SemVer が必要です".into(),
            ));
        }
        let capability = PackageCapability { id, version };
        if capabilities.contains(&capability) {
            return Err(PackageError::Malformed(
                "capability が重複しています".into(),
            ));
        }
        capabilities.push(capability);
    }
    Ok(capabilities)
}

fn parse_requirements(value: &Value) -> Result<Vec<ContractRequirement>, PackageError> {
    let array = value
        .as_array()
        .filter(|items| !items.is_empty())
        .ok_or_else(|| PackageError::Malformed("requires が空".to_owned()))?;
    let mut requirements = Vec::with_capacity(array.len());
    for item in array {
        let object = item
            .as_object()
            .ok_or_else(|| PackageError::Malformed("requires の項目が object でない".to_owned()))?;
        reject_unknown_and_missing(object, &REQUIREMENT_FIELDS, &REQUIREMENT_FIELDS, "requires")?;
        let contract: crate::ContractId = serde_json::from_value(object["contract"].clone())
            .map_err(|error| PackageError::Malformed(format!("contract が不正: {error}")))?;
        let minimum = semver::Version::parse(
            object["minimum"]
                .as_str()
                .ok_or_else(|| PackageError::Malformed("minimum が文字列でない".to_owned()))?,
        )
        .map_err(|error| PackageError::Malformed(format!("minimum が version でない: {error}")))?;
        let maximum = semver::Version::parse(
            object["maximum"]
                .as_str()
                .ok_or_else(|| PackageError::Malformed("maximum が文字列でない".to_owned()))?,
        )
        .map_err(|error| PackageError::Malformed(format!("maximum が version でない: {error}")))?;
        let requirement = ContractRequirement::new(contract, minimum, maximum)
            .map_err(|_| PackageError::Malformed("requires の版の範囲が逆転している".to_owned()))?;
        requirements.push(requirement);
    }
    Ok(requirements)
}

fn parse_files(value: &Value) -> Result<Vec<PackageFile>, PackageError> {
    let array = value
        .as_array()
        .filter(|items| !items.is_empty())
        .ok_or_else(|| PackageError::Malformed("files が空".to_owned()))?;
    let mut files = Vec::with_capacity(array.len());
    let mut seen = BTreeMap::new();
    for item in array {
        let object = item
            .as_object()
            .ok_or_else(|| PackageError::Malformed("files の項目が object でない".to_owned()))?;
        reject_unknown_and_missing(object, &FILE_FIELDS, &FILE_FIELDS, "files")?;
        let path = object["path"]
            .as_str()
            .ok_or_else(|| PackageError::Malformed("path が文字列でない".to_owned()))?;
        validate_member_path(path)?;
        let sha256 = object["sha256"]
            .as_str()
            .filter(|digest| valid_sha256(digest))
            .ok_or_else(|| PackageError::Malformed(format!("sha256 が不正: {path}")))?;
        if seen.insert(path.to_owned(), ()).is_some() {
            return Err(PackageError::Malformed(format!(
                "同じ path を 2 回宣言している: {path}"
            )));
        }
        files.push(PackageFile {
            path: path.to_owned(),
            sha256: sha256.to_owned(),
        });
    }
    Ok(files)
}

pub(super) fn verify_files(
    manifest: &PackageManifest,
    archive: &BTreeMap<String, Vec<u8>>,
) -> Result<(), PackageError> {
    let declared: BTreeMap<&str, ()> = manifest
        .files
        .iter()
        .map(|file| (file.path.as_str(), ()))
        .collect();
    for file in &manifest.files {
        let bytes = archive.get(&file.path).ok_or_else(|| {
            PackageError::Malformed(format!("宣言された file がない: {}", file.path))
        })?;
        if sha256_hex(bytes) != file.sha256 {
            return Err(PackageError::Malformed(format!(
                "SHA-256 が一致しない: {}",
                file.path
            )));
        }
    }
    // 宣言していない file を展開すると、manifest の署名が及ばない内容を置くことになる。
    for name in archive.keys() {
        if name == MANIFEST_NAME || declared.contains_key(name.as_str()) {
            continue;
        }
        return Err(PackageError::Malformed(format!(
            "宣言されていない file がある: {name}"
        )));
    }
    Ok(())
}

/// 検証済みの内容を一時 directory に書く。置き換えは [`swap`] で行う。
///
/// 一時 directory を導入済みの置き場所と同じ親に作るため、`rename` が同じ volume 内で
/// 完結する。
fn valid_sha256(digest: &str) -> bool {
    digest.len() == 64
        && digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn sha256_hex(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn reject_unknown_and_missing(
    object: &serde_json::Map<String, Value>,
    required: &[&str],
    allowed: &[&str],
    label: &str,
) -> Result<(), PackageError> {
    if let Some(unknown) = object.keys().find(|key| !allowed.contains(&key.as_str())) {
        return Err(PackageError::Malformed(format!(
            "{label} に未知の field: {unknown}"
        )));
    }
    if let Some(missing) = required.iter().find(|field| !object.contains_key(**field)) {
        return Err(PackageError::Malformed(format!(
            "{label} に field が足りない: {missing}"
        )));
    }
    Ok(())
}
