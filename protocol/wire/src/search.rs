use serde::{Deserialize, Serialize};

use crate::{WorkspaceId, WorkspaceRelativePath};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// Workspace の全文検索を要求する。
pub struct WorkspaceSearchRequest {
    pub workspace_id: WorkspaceId,
    /// 空文字は結果なしとして扱う。上限は Host の検索実装が決める。
    pub query: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// Workspace の全文検索結果。
pub struct WorkspaceSearchResponse {
    pub workspace_id: WorkspaceId,
    pub hits: Vec<WorkspaceSearchHit>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
/// 1 件の検索結果。位置は Workspace 相対 path と 1 始まりの行・UTF-8 column。
pub struct WorkspaceSearchHit {
    pub path: WorkspaceRelativePath,
    pub line: u64,
    pub utf8_column: u64,
    pub preview: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_request_and_response_round_trip() {
        let workspace_id = WorkspaceId::try_new("workspace-1").unwrap();
        let request = WorkspaceSearchRequest {
            workspace_id: workspace_id.clone(),
            query: "検索対象".to_owned(),
        };
        let response = WorkspaceSearchResponse {
            workspace_id,
            hits: vec![WorkspaceSearchHit {
                path: WorkspaceRelativePath::parse("src/main.rs").unwrap(),
                line: 3,
                utf8_column: 5,
                preview: "検索対象".to_owned(),
            }],
        };

        let encoded = serde_json::to_string(&request).unwrap();
        assert_eq!(
            serde_json::from_str::<WorkspaceSearchRequest>(&encoded).unwrap(),
            request
        );
        let encoded = serde_json::to_string(&response).unwrap();
        assert_eq!(
            serde_json::from_str::<WorkspaceSearchResponse>(&encoded).unwrap(),
            response
        );
    }
}
