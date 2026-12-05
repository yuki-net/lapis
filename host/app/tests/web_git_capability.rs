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

/// 宣言が検証済みでない Host は、Session の capability に関わらず dispatch を閉じる。
///
/// 操作ごとの能力は package の `dispatch` 宣言から読む。Host は操作名を持たないため、
/// 実行中 package の manifest が無ければ能力を判定できず、dispatch を実行しない。
/// この場合 Client へは汎用の失敗文言だけを返し、拡張や Host の内部情報を渡さない。
///
/// `client/core/src/web_capabilities.rs` の Web の capability 集合で
/// `workspace.git.read` を欠く Session が実際に拒否されることは、宣言を持つ package を
/// 導入した extensions route の e2e で確認する。
#[test]
fn web_session_dispatch_is_closed_without_a_verified_declaration() {
    let env = env();
    let rt = runtime();
    let dispatch = RequestBody::HostExtensionDispatch(HostExtensionDispatchRequest {
        id: "snowfairy.git".into(),
        operation: "git.v1.status".into(),
        payload: "{}".into(),
    });
    let web_without_read = [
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
        &extension_capabilities(&web_without_read),
    );
    let denied = handle(&rt, &env, &session, 1, dispatch);
    assert!(
        matches!(denied, ResponseBody::Error(ref error)
            if error.detail.as_deref() == Some("拡張の操作に失敗しました")),
        "宣言が無ければ拒否し、内部の文言は返さない: {denied:?}"
    );
}
