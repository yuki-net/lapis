//! Remote 接続の仮想 root 外に出る path が Host へ送られないことを検証する。
//!
//! path 検査は request を送る前に client 側で完結するため、接続を張らずに検証できる。

use std::{net::SocketAddr, path::PathBuf, sync::Arc};

use host_app::BackendClient;
use host_remote::{CredentialHandle, CredentialId, QuicConnectionConfig};
use protocol_wire::{
    CURRENT_PROTOCOL, CapabilitySet, ClientId, ClientKind, HelloRequest, ProtocolRange, WorkspaceId,
};
use rustls::pki_types::CertificateDer;

/// 接続を張らずに Remote 接続の client を組み立てる（workspace 指定済みなら接続しない）。
fn remote_client(root: PathBuf) -> BackendClient {
    let config = QuicConnectionConfig {
        address: SocketAddr::from(([127, 0, 0, 1], 1)),
        server_name: "localhost".to_owned(),
        certificate: CertificateDer::from(vec![0x30, 0x00]),
        hello: HelloRequest {
            protocol: ProtocolRange::exact(CURRENT_PROTOCOL),
            client_id: ClientId::try_new("test-client").unwrap(),
            client_name: "test".to_owned(),
            client_kind: ClientKind::Desktop,
            requested_capabilities: CapabilitySet::default(),
        },
        workspace_id: Some(WorkspaceId::try_new("workspace-1").unwrap()),
        host_id: None,
        credential: Arc::new(CredentialHandle::from_parts(
            CredentialId::parse("0123456789abcdef0123456789abcdef").unwrap(),
            &mut [0xab; 32],
        )),
    };
    BackendClient::remote(root, config).unwrap()
}

#[test]
fn remote_namespace_rejects_paths_outside_the_virtual_root() {
    let root = std::env::temp_dir().join("snowfairy-remote-namespace-test");
    let outside = tempfile::tempdir().unwrap();
    let client = remote_client(root.clone());
    let documents = client.documents();

    assert!(
        documents.open(&outside.path().join("file.ts")).is_err(),
        "仮想 root の外の絶対 path は Host へ送られない"
    );
    assert!(
        documents.open(&root.join("..").join("escape.ts")).is_err(),
        "親ディレクトリへ逃げる path は拒否する"
    );
}

#[test]
fn remote_client_root_must_be_absolute_and_stay_inside() {
    let config = || QuicConnectionConfig {
        address: SocketAddr::from(([127, 0, 0, 1], 1)),
        server_name: "localhost".to_owned(),
        certificate: CertificateDer::from(vec![0x30, 0x00]),
        hello: HelloRequest {
            protocol: ProtocolRange::exact(CURRENT_PROTOCOL),
            client_id: ClientId::try_new("test-client").unwrap(),
            client_name: "test".to_owned(),
            client_kind: ClientKind::Desktop,
            requested_capabilities: CapabilitySet::default(),
        },
        workspace_id: Some(WorkspaceId::try_new("workspace-1").unwrap()),
        host_id: None,
        credential: Arc::new(CredentialHandle::from_parts(
            CredentialId::parse("0123456789abcdef0123456789abcdef").unwrap(),
            &mut [0xab; 32],
        )),
    };
    assert!(BackendClient::remote(PathBuf::from("relative-root"), config()).is_err());
    let root = std::env::temp_dir().join("snowfairy-remote-namespace-test");
    assert!(
        BackendClient::remote(root.join("..").join("escaped"), config()).is_err(),
        "root に ParentDir があってはいけない"
    );
}
