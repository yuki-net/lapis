use std::path::PathBuf;

use super::host_executable;

#[test]
fn host_is_resolved_from_debug_release_and_test_directories() {
    for profile in ["debug", "release"] {
        let output = PathBuf::from("target").join(profile);
        let expected = output.join(format!("snowfairy-host{}", std::env::consts::EXE_SUFFIX));
        assert_eq!(
            host_executable(&output.join("snowfairy.exe")).unwrap(),
            expected
        );
        assert_eq!(
            host_executable(&output.join("deps").join("snowfairy-test.exe")).unwrap(),
            expected
        );
    }
}

mod remote_namespace_tests {
    use std::sync::Arc;

    use host_remote::{CredentialHandle, CredentialId, QuicConnectionConfig};
    use protocol_wire::{
        CURRENT_PROTOCOL, ClientId, ClientKind, HelloRequest, ProtocolRange, WorkspaceId,
    };
    use rustls::pki_types::CertificateDer;

    use super::super::{BackendClient, Source};

    /// 接続を張らずに Remote 接続の client を組み立てる。
    fn remote_client(root: std::path::PathBuf) -> BackendClient {
        let config = QuicConnectionConfig {
            address: std::net::SocketAddr::from(([127, 0, 0, 1], 1)),
            server_name: "localhost".to_owned(),
            certificate: CertificateDer::from(vec![0x30, 0x00]),
            hello: HelloRequest {
                protocol: ProtocolRange::exact(CURRENT_PROTOCOL),
                client_id: ClientId::try_new("test-client").unwrap(),
                client_name: "test".to_owned(),
                client_kind: ClientKind::Desktop,
                requested_capabilities: Default::default(),
            },
            workspace_id: Some(WorkspaceId::try_new("workspace-1").unwrap()),
            host_id: None,
            credential: Arc::new(CredentialHandle::from_parts(
                CredentialId::parse("0123456789abcdef0123456789abcdef").unwrap(),
                &mut [0xab; 32],
            )),
        };
        BackendClient {
            source: Source::Quic {
                root,
                config: Arc::new(config),
            },
        }
    }

    /// Remote の仮想 root の外に出る path は Host へ送られず拒否される。
    #[test]
    fn remote_namespace_rejects_paths_outside_the_virtual_root() {
        let root = std::env::temp_dir().join("snowfairy-remote-namespace-test");
        let outside = tempfile::tempdir().unwrap();
        let client = remote_client(root.clone());

        assert_eq!(
            client.normalize_path(&root.join("remote.ts")).unwrap(),
            root.join("remote.ts")
        );
        assert!(
            client
                .normalize_path(&root.join("..").join("escape.ts"))
                .is_err(),
            "親ディレクトリへ逃げる path は拒否する"
        );
        assert!(
            client
                .normalize_path(&outside.path().join("file.ts"))
                .is_err(),
            "仮想 root の外の絶対 path は拒否する"
        );
        assert!(
            client
                .normalize_file(&root.join("..").join("x.ts"))
                .is_err()
        );
    }
}
