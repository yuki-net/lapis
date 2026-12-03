//! Web Client の capability で Git 拡張の読み取りが守られることを確認する。

mod common;

use common::{Scope, env, grant, handle, runtime};
use protocol_wire::*;

fn extension_capabilities(extra: &[&str]) -> CapabilitySet {
    let mut capabilities = vec![CapabilityId::try_new(capability::WORKSPACES_CONNECT).unwrap()];
    capabilities.extend(
        extra
            .iter()
            .map(|value| CapabilityId::try_new(*value).unwrap()),
    );
    CapabilitySet::try_new(capabilities).unwrap()
}

/// client/core/src/web_capabilities.rs の Web と同じ集合から
/// `workspace.git.read` だけを差し替えて、Session の関門を確認する。
#[test]
fn web_session_without_git_read_cannot_dispatch_git_status() {
    let env = env();
    let rt = runtime();
    let dispatch = RequestBody::HostExtensionDispatch(HostExtensionDispatchRequest {
        id: "snowfairy.git".into(),
        operation: "git.v1.status".into(),
        payload: "{}".into(),
    });
    let without_read = [
        capability::WORKSPACES,
        capability::WORKSPACES_CONNECT,
        capability::WORKSPACES_SWITCH,
        capability::WORKSPACE_SYNC,
        capability::WORKSPACE_TERMINAL,
        capability::WORKBENCH_WRITE,
        capability::DOCUMENTS_READ,
        capability::DOCUMENTS_WRITE,
        capability::FILES_READ,
        capability::FILES_WRITE,
        capability::EXTENSIONS_READ,
        capability::EXTENSIONS_MANAGE,
        capability::EXTENSIONS_EXECUTE,
    ];
    let (_credential, session) = grant(
        &env,
        Scope::Workspace,
        "web-without-git",
        &extension_capabilities(&without_read),
    );
    let denied = handle(&rt, &env, &session, 1, dispatch.clone());
    assert!(
        matches!(denied, ResponseBody::Error(ref error)
            if error.detail.as_deref().is_some_and(|detail| detail.contains("workspace.git.read"))),
        "Web の capability でも read が無ければ拒否する: {denied:?}"
    );

    let mut with_read = without_read.to_vec();
    with_read.push(capability::WORKSPACE_GIT_READ);
    let (_credential, session) = grant(
        &env,
        Scope::Workspace,
        "web-with-git",
        &extension_capabilities(&with_read),
    );
    let passed = handle(&rt, &env, &session, 2, dispatch);
    assert!(
        matches!(passed, ResponseBody::Error(ref error)
            if error.detail.as_deref().is_some_and(|detail| !detail.contains("workspace.git.read"))),
        "read を持つ Web は Session の関門を通過する: {passed:?}"
    );
}
