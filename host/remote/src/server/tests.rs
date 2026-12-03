use super::*;
use protocol_wire::CapabilitySet;

use crate::{
    AuthConfig, AuthPolicy, CredentialLifetime, PairingLifetime, RemoteAuth, RemoteResponseFuture,
};

struct UnusedHandler;

impl RemoteRequestHandler for UnusedHandler {
    fn handle(
        &self,
        _session: crate::SessionGrant,
        _request: protocol_wire::RequestEnvelope,
    ) -> RemoteResponseFuture<'_> {
        Box::pin(async { panic!("disabled server must not dispatch requests") })
    }
}

#[test]
fn disabled_remote_cannot_start_listening() {
    let auth = test_auth();
    let auth = Arc::new(std::sync::Mutex::new(auth));
    let tls = test_tls_config();
    let result = RemoteServer::start(
        RemoteServerConfig::new("127.0.0.1:0".parse().unwrap(), tls, RemoteLimits::default()),
        auth,
        Arc::new(UnusedHandler),
    );

    assert!(matches!(result, Err(RemoteServerError::RemoteDisabled)));
}

#[test]
fn enabled_server_reports_bound_address_and_shuts_down() {
    let mut auth = test_auth();
    auth.enable();
    let server = RemoteServer::start(
        RemoteServerConfig::new(
            "127.0.0.1:0".parse().unwrap(),
            test_tls_config(),
            RemoteLimits::default(),
        ),
        Arc::new(std::sync::Mutex::new(auth)),
        Arc::new(UnusedHandler),
    )
    .unwrap();

    assert!(server.listening_address().port() > 0);
    server.shutdown().unwrap();
}

fn test_auth() -> RemoteAuth {
    RemoteAuth::system(
        AuthConfig::new(
            PairingLifetime::new(10).unwrap(),
            CredentialLifetime::new(20).unwrap(),
        ),
        AuthPolicy::new(CapabilitySet::default()),
    )
}

fn test_tls_config() -> Tls13ServerConfig {
    use rustls::server::{ClientHello, ResolvesServerCert};

    #[derive(Debug)]
    struct NoCertificate;

    impl ResolvesServerCert for NoCertificate {
        fn resolve(
            &self,
            _client_hello: ClientHello<'_>,
        ) -> Option<Arc<rustls::sign::CertifiedKey>> {
            None
        }
    }

    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_protocol_versions(&[&rustls::version::TLS13])
    .unwrap()
    .with_no_client_auth()
    .with_cert_resolver(Arc::new(NoCertificate));
    Tls13ServerConfig::from_test_config(config)
}
