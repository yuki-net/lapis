//! managed Host の Web 向け認証（招待・ペアリング・端末失効）と、別プロセスの
//! Web ページからの直接接続を検証する。

use remote::*;
use std::{
    io::{BufRead, BufReader},
    net::SocketAddr,
    process::{Child, Command, Stdio},
    time::Duration,
};
use wire::*;

pub(super) struct ManagedHost {
    process: Child,
    bootstrap: serde_json::Value,
}

impl ManagedHost {
    pub(super) fn start(root: &std::path::Path, state: &std::path::Path) -> Self {
        let mut command = Command::new(env!("CARGO_BIN_EXE_snowfairy-host"));
        command
            .args([
                std::ffi::OsStr::new("--managed-host"),
                root.as_os_str(),
                state.as_os_str(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let mut process = command.spawn().unwrap();
        let mut line = String::new();
        BufReader::new(process.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let bootstrap = serde_json::from_str(&line).expect("managed Host bootstrap");
        Self { process, bootstrap }
    }

    pub(super) async fn connect(&self) -> QuicClient {
        let address: SocketAddr = self.bootstrap["address"].as_str().unwrap().parse().unwrap();
        let certificate: Vec<u8> =
            serde_json::from_value(self.bootstrap["certificate"].clone()).unwrap();
        QuicClient::connect(
            address,
            "lapis-host",
            certificate.into(),
            RemoteLimits::default(),
        )
        .await
        .unwrap()
    }

    pub(super) async fn owner(&self) -> QuicClient {
        let mut client = self.connect().await;
        let id =
            CredentialId::parse(self.bootstrap["credential"].as_str().unwrap().to_owned()).unwrap();
        let bytes: Vec<u8> = serde_json::from_value(self.bootstrap["secret"].clone()).unwrap();
        let secret = zeroize::Zeroizing::new(<[u8; 32]>::try_from(bytes).unwrap());
        let hello = hello(self.bootstrap["client"].as_str().unwrap());
        client
            .send(&ClientMessage::Authenticate(AuthenticateRequest::new_auto(
                hello, &id, &secret,
            )))
            .await
            .unwrap();
        assert!(matches!(
            receive(&mut client).await,
            ServerMessage::Authenticated(_)
        ));
        client
    }

    /// Host の QUIC 接続先。invite fragment の組み立てに使う。
    pub(super) fn quic_endpoint(&self) -> (SocketAddr, String, Vec<u8>) {
        let address: SocketAddr = self.bootstrap["address"].as_str().unwrap().parse().unwrap();
        let server_name = self.bootstrap["server_name"].as_str().unwrap().to_owned();
        let certificate: Vec<u8> =
            serde_json::from_value(self.bootstrap["certificate"].clone()).unwrap();
        (address, server_name, wire::sha256(&certificate))
    }
}

impl Drop for ManagedHost {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// Host とは別に起動した Web ページサーバー。Host はこのプロセスを管理しない。
pub(super) struct WebPage {
    process: Child,
    pub(super) page_url: String,
}

impl WebPage {
    pub(super) fn start(bind: &str) -> Self {
        let executable = std::path::PathBuf::from(
            std::env::var_os("LAPIS_TEST_WEB_EXECUTABLE").expect("snowfairy-web"),
        );
        let dist =
            std::path::PathBuf::from(std::env::var_os("LAPIS_TEST_WEB_DIST").expect("web dist"));
        // 空きポートを選び、ページサーバーを独立プロセスとして起動する。
        let probe = std::net::TcpListener::bind((bind, 0)).unwrap();
        let port = probe.local_addr().unwrap().port();
        drop(probe);
        let page_url = format!("http://{bind}:{port}/");
        let mut command = Command::new(executable);
        command
            .arg("--listen")
            .arg(format!("{bind}:{port}"))
            .arg("--origin")
            .arg(&page_url)
            .arg("--dist")
            .arg(&dist)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000);
        }
        let process = command.spawn().unwrap();
        let page = Self { process, page_url };
        // 起動を待つ。Host の管理ではないため ready 行は無い。
        let address: SocketAddr = format!("{bind}:{port}").parse().unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(15);
        while std::net::TcpStream::connect_timeout(&address, Duration::from_millis(100)).is_err() {
            assert!(
                std::time::Instant::now() < deadline,
                "Web page server did not start"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
        page
    }
}

impl Drop for WebPage {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

pub(super) fn hello(id: &str) -> HelloRequest {
    HelloRequest {
        protocol: ProtocolRange::exact(CURRENT_PROTOCOL),
        client_id: ClientId::try_new(id).unwrap(),
        client_name: "Web test".into(),
        client_kind: ClientKind::Desktop,
        requested_capabilities: host::supported_capabilities(),
    }
}

pub(super) async fn receive(client: &mut QuicClient) -> ServerMessage {
    tokio::time::timeout(Duration::from_secs(10), client.recv())
        .await
        .unwrap()
        .unwrap()
}

pub(super) async fn request(client: &mut QuicClient, id: &str, body: RequestBody) -> ResponseBody {
    client
        .send(&ClientMessage::Request(RequestEnvelope {
            request_id: RequestId::try_new(id).unwrap(),
            body,
        }))
        .await
        .unwrap();
    loop {
        if let ServerMessage::Response(response) = receive(client).await {
            return response.body;
        }
    }
}
