//! dispatch 操作の能力と resource 予約。宣言は package が持ち、Host は解釈しない。

use host_extensions_entry::PackageDispatchPolicy;

/// 操作が必要とする能力。宣言に無ければ承認を要求しない。
pub(crate) fn required_capability(
    policy: &PackageDispatchPolicy,
    operation: &str,
    payload: &str,
) -> Option<String> {
    let value = serde_json::from_str::<serde_json::Value>(payload).ok();
    if let Some(rule) = policy
        .payload_capabilities
        .iter()
        .find(|rule| rule.operation == operation)
        && let Some(selected) = value
            .as_ref()
            .and_then(|value| pointer(value, &rule.pointer))
        && rule.values.iter().any(|candidate| candidate == selected)
    {
        return Some(rule.capability.clone());
    }
    policy
        .operations
        .get(operation)
        .cloned()
        .or_else(|| policy.default.clone())
}

/// 実行前に Host が使用中を確認する resource の ID。宣言が無ければ予約しない。
pub(crate) fn resource_id(
    policy: &PackageDispatchPolicy,
    operation: &str,
    payload: &str,
) -> Option<String> {
    let field = policy.resource_fields.get(operation)?;
    serde_json::from_str::<serde_json::Value>(payload)
        .ok()?
        .get(field)
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned)
}

fn pointer<'a>(value: &'a serde_json::Value, pointer: &str) -> Option<&'a str> {
    let mut current = value;
    for part in pointer.trim_start_matches('/').split('/') {
        current = current.get(part)?;
    }
    current.as_str()
}

#[cfg(test)]
mod tests {
    use super::*;
    use host_extensions_entry::PayloadCapability;

    fn policy() -> PackageDispatchPolicy {
        PackageDispatchPolicy {
            operations: [
                ("ext.v1.list".to_owned(), "workspace.data.read".to_owned()),
                (
                    "ext.v1.action".to_owned(),
                    "workspace.data.write".to_owned(),
                ),
            ]
            .into_iter()
            .collect(),
            payload_capabilities: vec![PayloadCapability {
                operation: "ext.v1.action".to_owned(),
                pointer: "/request/action/action".to_owned(),
                values: vec!["diff".to_owned(), "history".to_owned()],
                capability: "workspace.data.read".to_owned(),
            }],
            default: Some("workspace.data.write".to_owned()),
            resource_fields: [("ext.v1.discard".to_owned(), "resource_id".to_owned())]
                .into_iter()
                .collect(),
        }
    }

    #[test]
    fn operations_declare_their_capability() {
        assert_eq!(
            required_capability(&policy(), "ext.v1.list", "{}").as_deref(),
            Some("workspace.data.read")
        );
        assert_eq!(
            required_capability(&policy(), "ext.v1.action", r#"{"request":{}}"#).as_deref(),
            Some("workspace.data.write")
        );
        // 宣言に無い操作は default（書き込み）へ倒す。
        assert_eq!(
            required_capability(&policy(), "ext.v1.unknown", "{}").as_deref(),
            Some("workspace.data.write")
        );
    }

    #[test]
    fn payload_selects_the_capability() {
        for action in ["diff", "history"] {
            let payload = serde_json::json!({ "request": { "action": { "action": action } } });
            assert_eq!(
                required_capability(&policy(), "ext.v1.action", &payload.to_string()).as_deref(),
                Some("workspace.data.read"),
                "{action}"
            );
        }
        let payload = serde_json::json!({ "request": { "action": { "action": "commit" } } });
        assert_eq!(
            required_capability(&policy(), "ext.v1.action", &payload.to_string()).as_deref(),
            Some("workspace.data.write")
        );
        // payload が読めない場合も宣言した操作の能力へ倒す。
        assert_eq!(
            required_capability(&policy(), "ext.v1.action", "not json").as_deref(),
            Some("workspace.data.write")
        );
    }

    #[test]
    fn resource_operations_declare_the_payload_field() {
        assert_eq!(
            resource_id(&policy(), "ext.v1.discard", r#"{"resource_id":"r-1"}"#).as_deref(),
            Some("r-1")
        );
        assert_eq!(resource_id(&policy(), "ext.v1.list", "{}"), None);
    }
}
