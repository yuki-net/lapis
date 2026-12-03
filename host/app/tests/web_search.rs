use host_app::BackendHost;
use protocol_wire::{RequestBody, ResponseBody, WorkspaceSearchRequest};

#[test]
fn web_search_reads_the_registered_workspace_through_the_host() {
    let root = tempfile::tempdir().unwrap();
    std::fs::create_dir(root.path().join("src")).unwrap();
    std::fs::write(root.path().join("src/main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(root.path().join("src/note.md"), "検索対象\n").unwrap();
    let host = BackendHost::start().unwrap();
    let client = host.connect(root.path()).unwrap();

    let response = client
        .request(RequestBody::WorkspaceSearch(WorkspaceSearchRequest {
            workspace_id: client.workspace_id().clone(),
            query: "検索対象".to_owned(),
        }))
        .unwrap();

    let ResponseBody::WorkspaceSearch(response) = response else {
        panic!("search response required");
    };
    assert_eq!(response.hits.len(), 1);
    assert_eq!(response.hits[0].path.as_str(), "src/note.md");
    assert_eq!(response.hits[0].preview, "検索対象");
}
