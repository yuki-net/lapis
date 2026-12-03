//! Web の拡張管理応答を、要求と接続に結び付けて検証する。

use protocol_wire::ResponseBody;

pub(crate) fn validate_dispatch_response(
    response: Result<ResponseBody, String>,
    current: bool,
    request: &protocol_wire::HostExtensionDispatchRequest,
) -> Result<protocol_wire::HostExtensionDispatchResponse, String> {
    if !current {
        return Err("Host の接続が変更されました".into());
    }
    match response? {
        ResponseBody::HostExtensionDispatch(value)
            if value.id == request.id && value.operation == request.operation =>
        {
            Ok(value)
        }
        _ => Err("Host の拡張操作応答が不正です".into()),
    }
}

pub(crate) fn validate_capabilities_response(
    response: Result<ResponseBody, String>,
    current: bool,
    id: &str,
) -> Result<protocol_wire::HostExtensionCapabilitiesResponse, String> {
    if !current {
        return Err("Host の接続が変更されました".into());
    }
    match response? {
        ResponseBody::HostExtensionCapabilities(value) if value.id == id => Ok(value),
        _ => Err("Host の能力応答が不正です".into()),
    }
}

pub(crate) fn validate_capability_update_response(
    response: Result<ResponseBody, String>,
    current: bool,
    request: &protocol_wire::HostExtensionSetCapabilityRequest,
) -> Result<(), String> {
    if !current {
        return Err("Host の接続が変更されました".into());
    }
    match response? {
        ResponseBody::HostExtensionSetCapability(value)
            if value.id == request.id
                && value.manifest_digest == request.manifest_digest
                && value.capability == request.capability
                && value.version == request.version
                && value.approved == request.approved =>
        {
            Ok(())
        }
        _ => Err("Host の能力管理応答が不正です".into()),
    }
}

pub(crate) fn validate_response(
    response: Result<ResponseBody, String>,
    connection_current: bool,
    id: &str,
    enabled: bool,
) -> Result<(), String> {
    if !connection_current {
        return Err("Host の接続が変更されました".to_owned());
    }
    match response? {
        ResponseBody::HostExtensionSetEnabled(result)
            if result.id == id && result.enabled == enabled =>
        {
            Ok(())
        }
        _ => Err("Host の拡張管理応答が不正です".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use protocol_wire::HostExtensionSetEnabledResponse;

    #[test]
    fn dispatch_response_requires_current_connection_and_matching_request() {
        let input = protocol_wire::HostExtensionDispatchRequest {
            id: "dev.example".into(),
            operation: "inspect".into(),
            payload: "{}".into(),
        };
        let reply = || {
            Ok(ResponseBody::HostExtensionDispatch(
                protocol_wire::HostExtensionDispatchResponse {
                    id: input.id.clone(),
                    operation: input.operation.clone(),
                    result: "ok".into(),
                },
            ))
        };
        assert!(validate_dispatch_response(reply(), true, &input).is_ok());
        assert!(validate_dispatch_response(reply(), false, &input).is_err());
        let mut different = input.clone();
        different.operation = "delete".into();
        assert!(validate_dispatch_response(reply(), true, &different).is_err());
        different.operation = input.operation.clone();
        different.id = "dev.other".into();
        assert!(validate_dispatch_response(reply(), true, &different).is_err());
        assert!(validate_dispatch_response(Err("forbidden".into()), true, &input).is_err());
    }

    #[test]
    fn failed_or_stale_web_responses_never_report_success() {
        assert_eq!(
            validate_response(Err("forbidden".into()), true, "dev.test", false),
            Err("forbidden".into())
        );
        let reply = || {
            Ok(ResponseBody::HostExtensionSetEnabled(
                HostExtensionSetEnabledResponse {
                    id: "dev.test".into(),
                    enabled: false,
                },
            ))
        };
        assert!(validate_response(reply(), false, "dev.test", false).is_err());
        assert!(validate_response(reply(), true, "dev.test", true).is_err());
        assert!(validate_response(reply(), true, "dev.test", false).is_ok());
    }

    #[test]
    fn capability_results_are_bound_to_request_and_connection() {
        let input = protocol_wire::HostExtensionSetCapabilityRequest {
            id: "dev.example".into(),
            manifest_digest: "a".repeat(64),
            capability: "process.pty".into(),
            version: "1.0.0".into(),
            approved: true,
        };
        let reply = || {
            Ok(ResponseBody::HostExtensionSetCapability(
                protocol_wire::HostExtensionSetCapabilityResponse {
                    id: input.id.clone(),
                    manifest_digest: input.manifest_digest.clone(),
                    capability: input.capability.clone(),
                    version: input.version.clone(),
                    approved: input.approved,
                },
            ))
        };
        assert!(validate_capability_update_response(reply(), false, &input).is_err());
        let mut wrong = input.clone();
        wrong.approved = false;
        assert!(validate_capability_update_response(reply(), true, &wrong).is_err());
        assert!(
            validate_capability_update_response(Err("forbidden".into()), true, &input).is_err()
        );
        assert!(validate_capability_update_response(reply(), true, &input).is_ok());
        let list = || {
            Ok(ResponseBody::HostExtensionCapabilities(
                protocol_wire::HostExtensionCapabilitiesResponse {
                    id: input.id.clone(),
                    manifest_digest: input.manifest_digest.clone(),
                    capabilities: vec![],
                },
            ))
        };
        assert!(validate_capabilities_response(list(), false, &input.id).is_err());
        assert!(validate_capabilities_response(list(), true, "other").is_err());
        assert!(validate_capabilities_response(list(), true, &input.id).is_ok());
    }
}
