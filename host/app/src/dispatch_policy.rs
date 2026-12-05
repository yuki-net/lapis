//! dispatch 操作の能力と resource 予約。宣言は package が持ち、Host は解釈しない。

use host_extensions_entry::PackageDispatchPolicy;

/// 操作が必要とする能力。宣言に無ければ承認を要求しない。
pub(crate) fn required_capability(
    policy: &PackageDispatchPolicy,
    operation: &str,
    payload: &str,
) -> Option<String> {
    let value = serde_json::from_str::<serde_json::Value>(payload).ok();
    // 同じ操作に複数のルールを宣言できる。payload の条件まで一致した最初の
    // ルールだけを採用し、条件が合わないルールは飛ばす。
    if let Some(rule) = policy
        .payload_capabilities
        .iter()
        .filter(|rule| rule.operation == operation)
        .find(|rule| {
            value
                .as_ref()
                .and_then(|value| value.pointer(&rule.pointer))
                .and_then(serde_json::Value::as_str)
                .is_some_and(|selected| rule.values.iter().any(|candidate| candidate == selected))
        })
    {
        return Some(rule.capability.clone());
    }
    policy
        .operations
        .get(operation)
        .cloned()
        .or_else(|| policy.default.clone())
}

/// 呼び出し元 Session に `host.manage` まで要求する操作か。絶対 path を返す操作を
/// 拡張が宣言する。Host は操作名を知らない。
pub(crate) fn requires_manage(policy: &PackageDispatchPolicy, operation: &str) -> bool {
    policy
        .manage_operations
        .iter()
        .any(|declared| declared == operation)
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
            manage_operations: vec!["ext.v1.worktree".to_owned()],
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

    /// 同じ操作に複数のルールがある場合、payload の条件まで一致したルールだけを使う。
    #[test]
    fn payload_rules_are_matched_by_their_own_condition() {
        let mut policy = policy();
        policy.payload_capabilities.insert(
            0,
            PayloadCapability {
                operation: "ext.v1.action".to_owned(),
                pointer: "/request/action/action".to_owned(),
                values: vec!["commit".to_owned()],
                capability: "workspace.data.admin".to_owned(),
            },
        );
        let payload = serde_json::json!({ "request": { "action": { "action": "diff" } } });
        assert_eq!(
            required_capability(&policy, "ext.v1.action", &payload.to_string()).as_deref(),
            Some("workspace.data.read"),
            "先頭のルールは値が合わないので採用しない"
        );
        let payload = serde_json::json!({ "request": { "action": { "action": "commit" } } });
        assert_eq!(
            required_capability(&policy, "ext.v1.action", &payload.to_string()).as_deref(),
            Some("workspace.data.admin")
        );
    }

    /// `~1` を含むキーも JSON Pointer の規則どおりに解決する。
    #[test]
    fn payload_rules_follow_json_pointer_escaping() {
        let mut policy = policy();
        policy.payload_capabilities = vec![PayloadCapability {
            operation: "ext.v1.action".to_owned(),
            pointer: "/request/a~1b".to_owned(),
            values: vec!["diff".to_owned()],
            capability: "workspace.data.read".to_owned(),
        }];
        let payload = serde_json::json!({ "request": { "a/b": "diff" } });
        assert_eq!(
            required_capability(&policy, "ext.v1.action", &payload.to_string()).as_deref(),
            Some("workspace.data.read")
        );
    }

    #[test]
    fn declared_operations_require_host_manage() {
        assert!(requires_manage(&policy(), "ext.v1.worktree"));
        assert!(!requires_manage(&policy(), "ext.v1.list"));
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
