use crate::WorkspaceId;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// Workspace 操作の要求。
pub struct WorkspaceOperationRequest {
    pub workspace_id: WorkspaceId,
    pub operation: WorkspaceOperation,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "operation",
    content = "arguments",
    rename_all = "snake_case",
    deny_unknown_fields
)]
/// Workspace に対する操作。
///
/// Git の操作は Host の契約ではなく、導入済み拡張への汎用 dispatch と
/// `extension.event` で行う。ここには Host が本体として所有する操作だけを置く。
pub enum WorkspaceOperation {
    /// Host が所有するプロセスとその子孫。OS 全体の一覧は返さない。
    Processes,
    /// 所有する root とその子孫だけを終了する。
    TerminateProcess {
        root_id: protocol_types::process::ProcessRootId,
    },
}

impl WorkspaceOperation {
    pub const fn is_mutation(&self) -> bool {
        false
    }
    pub const fn required_capability(&self) -> &'static str {
        match self {
            Self::Processes => "workspace.process.read",
            Self::TerminateProcess { .. } => "workspace.process.control",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "result", content = "value", rename_all = "snake_case")]
/// Workspace 操作の結果。
pub enum WorkspaceOperationResponse {
    Processes(protocol_types::process::ProcessSnapshot),
    Completed,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{RequestBody, RequestEnvelope, RequestId, ResponseBody, ResponseEnvelope};
    use serde_json::Value;

    fn assert_no_internal_paths(value: &Value) {
        match value {
            Value::Object(fields) => {
                for (key, value) in fields {
                    assert!(!matches!(
                        key.as_str(),
                        "root" | "workspace_root" | "repository_root"
                    ));
                    assert_no_internal_paths(value);
                }
            }
            Value::Array(items) => {
                for item in items {
                    assert_no_internal_paths(item);
                }
            }
            _ => {}
        }
    }

    #[test]
    fn every_operation_round_trips_through_the_common_request_envelope() {
        let cases = vec![
            WorkspaceOperation::Processes,
            WorkspaceOperation::TerminateProcess {
                root_id: protocol_types::process::ProcessRootId::try_new("process-1").unwrap(),
            },
        ];
        for operation in cases {
            let request = RequestEnvelope {
                request_id: RequestId::try_new("request-1").unwrap(),
                body: RequestBody::WorkspaceExecute(WorkspaceOperationRequest {
                    workspace_id: WorkspaceId::try_new("workspace-1").unwrap(),
                    operation,
                }),
            };
            let encoded = serde_json::to_value(&request).unwrap();
            assert_eq!(encoded["type"], "workspace.execute");
            assert_no_internal_paths(&encoded);
            assert_eq!(
                serde_json::from_value::<RequestEnvelope>(encoded).unwrap(),
                request
            );
        }
    }

    #[test]
    fn every_result_round_trips_without_internal_roots() {
        let cases = [
            WorkspaceOperationResponse::Processes(
                protocol_types::process::ProcessSnapshot::default(),
            ),
            WorkspaceOperationResponse::Completed,
        ];
        for result in cases {
            let response = ResponseEnvelope {
                request_id: RequestId::try_new("request-1").unwrap(),
                body: ResponseBody::WorkspaceExecute(result),
            };
            let encoded = serde_json::to_value(&response).unwrap();
            assert_eq!(encoded["type"], "workspace.execute");
            assert_no_internal_paths(&encoded);
            assert_eq!(
                serde_json::from_value::<ResponseEnvelope>(encoded).unwrap(),
                response
            );
        }
    }

    #[test]
    fn process_operations_have_read_and_control_capabilities() {
        let terminate = WorkspaceOperation::TerminateProcess {
            root_id: protocol_types::process::ProcessRootId::try_new("process-1").unwrap(),
        };
        assert_eq!(
            WorkspaceOperation::Processes.required_capability(),
            "workspace.process.read"
        );
        assert_eq!(terminate.required_capability(), "workspace.process.control");
        assert!(!terminate.is_mutation());
    }
}
