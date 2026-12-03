//! Git 拡張の wire capability が Host の提示する能力に含まれることを確認する。

#[test]
fn supported_capabilities_include_git_read_and_write() {
    let capabilities = host_app::supported_capabilities();
    for id in ["workspace.git.read", "workspace.git.write"] {
        let capability = protocol_wire::CapabilityId::try_new(id).unwrap();
        assert!(
            capabilities.contains(&capability),
            "{id} が supported_capabilities に含まれる"
        );
    }
}
