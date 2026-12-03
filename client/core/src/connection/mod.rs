//! Host へ接続する Client 側の処理。
//!
//! 要求の照合は [`crate::ClientCore`] が持ち、この module は QUIC transport の寿命・
//! 再接続・購読配布を受け持つ。Host の runtime 型には依存しない。

mod credential;
mod quic;
mod session;
#[cfg(test)]
mod tests;

pub use credential::{CredentialHandle, SECRET_BYTES};
pub use quic::{ClientLimits, QuicClient};

use std::{
    fmt,
    net::SocketAddr,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

use protocol_wire::{
    AuthenticateRequest, CURRENT_PROTOCOL, ClientMessage, EventEnvelope, HelloRequest,
    HelloResponse, OidcRequest, PairRequest, RequestBody, ResponseBody, ServerMessage, SessionId,
    WorkspaceId,
};
use rustls::pki_types::CertificateDer;
use zeroize::Zeroizing;

/// Client 側の接続処理が返す失敗。Host の runtime の error 型とは分離する。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConnectionError {
    /// 接続が無い、または要求の待ち時間を過ぎた。
    Unavailable,
    /// transport の失敗。再接続で回復し得る。
    Connection(String),
    /// 認証拒否。一時切断として自動再接続しない。
    Rejected(String),
}

impl fmt::Display for ConnectionError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable => formatter.write_str("Hostに接続されていません"),
            Self::Connection(detail) | Self::Rejected(detail) => formatter.write_str(detail),
        }
    }
}

impl std::error::Error for ConnectionError {}

/// Host へ提示する認証材料。
#[derive(Clone)]
pub enum QuicAuth {
    Credential(Arc<CredentialHandle>),
    Oidc(Arc<Zeroizing<String>>),
}

#[derive(Clone)]
pub struct QuicConnectionConfig {
    pub address: SocketAddr,
    pub server_name: String,
    pub certificate: CertificateDer<'static>,
    pub hello: HelloRequest,
    /// 接続先 Workspace。None は認証後に Host の選択へ従う。
    pub workspace_id: Option<WorkspaceId>,
    /// 接続先 Host の永続 ID。認証応答または保存済み profile から得る。
    pub host_id: Option<String>,
    pub auth: QuicAuth,
}

impl QuicConnectionConfig {
    /// 招待はこの一回だけ交換し、再接続には発行済み credential を使う。
    pub async fn pair(
        address: SocketAddr,
        server_name: String,
        certificate: CertificateDer<'static>,
        hello: HelloRequest,
        workspace_id: Option<WorkspaceId>,
        token: &[u8; SECRET_BYTES],
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let mut client = QuicClient::connect(
            address,
            &server_name,
            certificate.clone(),
            ClientLimits::default(),
        )
        .await?;
        client
            .send(&ClientMessage::Pair(PairRequest::new(hello.clone(), token)))
            .await?;
        let message = tokio::time::timeout(Duration::from_secs(10), client.recv()).await??;
        let ServerMessage::Paired(mut paired) = message else {
            return Err("ペアリングが拒否されました".into());
        };
        if paired.hello.protocol != CURRENT_PROTOCOL {
            return Err("Protocolが一致しません".into());
        }
        // token に結び付いた Workspace を Host の応答から採用する。
        let workspace_id = paired.hello.workspace_id.clone().or(workspace_id);
        let host_id = paired.hello.host_id.clone();
        let credential = Arc::new(CredentialHandle::from_parts(
            paired.credential_id()?,
            &mut paired.take_secret()?,
        ));
        Ok(Self {
            address,
            server_name,
            certificate,
            hello,
            workspace_id,
            host_id,
            auth: QuicAuth::Credential(credential),
        })
    }

    /// 保存済みの OIDC ID Token で再接続する設定を作る。
    pub fn oidc(
        address: SocketAddr,
        server_name: String,
        certificate: CertificateDer<'static>,
        hello: HelloRequest,
        workspace_id: Option<WorkspaceId>,
        id_token: String,
    ) -> Self {
        Self {
            address,
            server_name,
            certificate,
            hello,
            workspace_id,
            host_id: None,
            auth: QuicAuth::Oidc(Arc::new(Zeroizing::new(id_token))),
        }
    }

    pub fn credential(&self) -> Option<&Arc<CredentialHandle>> {
        match &self.auth {
            QuicAuth::Credential(credential) => Some(credential),
            QuicAuth::Oidc(_) => None,
        }
    }

    pub fn id_token(&self) -> Option<&str> {
        match &self.auth {
            QuicAuth::Credential(_) => None,
            QuicAuth::Oidc(id_token) => Some(id_token.as_str()),
        }
    }

    /// 指定された認証材料で Host に接続し、検証済みの HelloResponse を返す。
    pub async fn verify(&self) -> Result<HelloResponse, ConnectionError> {
        let (client, hello) = self.authenticate().await?;
        client.shutdown().await;
        Ok(hello)
    }

    /// 認証済みの transport を返す。再接続でも同じ credential を使う。
    pub async fn authenticate(&self) -> Result<(QuicClient, HelloResponse), ConnectionError> {
        let mut client = QuicClient::connect(
            self.address,
            &self.server_name,
            self.certificate.clone(),
            ClientLimits::default(),
        )
        .await
        .map_err(|error| ConnectionError::Connection(error.to_string()))?;
        let message = match &self.auth {
            QuicAuth::Credential(credential) => {
                ClientMessage::Authenticate(match &self.workspace_id {
                    Some(workspace_id) => AuthenticateRequest::new(
                        self.hello.clone(),
                        workspace_id.clone(),
                        credential.id(),
                        credential.secret_bytes(),
                    ),
                    None => AuthenticateRequest::new_auto(
                        self.hello.clone(),
                        credential.id(),
                        credential.secret_bytes(),
                    ),
                })
            }
            QuicAuth::Oidc(id_token) => ClientMessage::Oidc(match &self.workspace_id {
                Some(workspace_id) => OidcRequest::new(
                    self.hello.clone(),
                    workspace_id.clone(),
                    id_token.to_string(),
                ),
                None => OidcRequest::new_auto(self.hello.clone(), id_token.to_string()),
            }),
        };
        client
            .send(&message)
            .await
            .map_err(|error| ConnectionError::Connection(error.to_string()))?;
        let message = tokio::time::timeout(Duration::from_secs(10), client.recv())
            .await
            .map_err(|_| ConnectionError::Connection("認証がtimeoutしました".to_owned()))?
            .map_err(|error| ConnectionError::Connection(error.to_string()))?;
        match message {
            ServerMessage::Authenticated(hello) if hello.protocol == CURRENT_PROTOCOL => {
                Ok((client, hello))
            }
            ServerMessage::Error(error) => Err(ConnectionError::Rejected(authentication_error(
                error.code.as_str(),
            ))),
            _ => Err(ConnectionError::Rejected(
                "Hostの認証が拒否されました".to_owned(),
            )),
        }
    }
}

fn authentication_error(code: &str) -> String {
    match code {
        protocol_wire::CREDENTIAL_EXPIRED => {
            "credentialの有効期限が切れています。再ペアリングしてください".to_owned()
        }
        protocol_wire::WORKSPACE_MISMATCH => {
            "指定したWorkspaceは、このcredentialの接続先ではありません".to_owned()
        }
        protocol_wire::WORKSPACE_UNAVAILABLE => {
            "指定したWorkspaceはHostに登録されていません".to_owned()
        }
        protocol_wire::HOST_MISMATCH => "保存しているcredentialは別のHostのものです".to_owned(),
        other => format!("Hostの認証が拒否されました: {other}"),
    }
}

/// 同期 port の呼出元は Desktop の機能 worker。UI thread から呼ばない。
/// socket・購読の寿命はこの worker だけが所有し、Drop で PTY を終了しない。
#[derive(Clone)]
pub struct QuicConnection {
    inner: Arc<ConnectionInner>,
}

struct ConnectionInner {
    workspace: WorkspaceId,
    /// 認証済み Session。再接続のたびに Host が新しい ID を返す。
    session: Arc<Mutex<Option<SessionId>>>,
    sender: tokio::sync::mpsc::Sender<Command>,
}

enum Command {
    Request(RequestBody, std::time::Instant, RequestReply),
    Subscribe(mpsc::SyncSender<mpsc::Receiver<EventEnvelope>>),
    Disconnect(mpsc::SyncSender<()>),
}

enum RequestReply {
    Sync(mpsc::SyncSender<Result<ResponseBody, ConnectionError>>),
    Async(tokio::sync::oneshot::Sender<Result<ResponseBody, ConnectionError>>),
}

impl RequestReply {
    fn is_cancelled(&self) -> bool {
        match self {
            Self::Sync(_) => false,
            Self::Async(sender) => sender.is_closed(),
        }
    }

    fn send(self, result: Result<ResponseBody, ConnectionError>) {
        match self {
            Self::Sync(sender) => {
                let _ = sender.send(result);
            }
            Self::Async(sender) => {
                let _ = sender.send(result);
            }
        }
    }
}

impl QuicConnection {
    pub fn connect(config: QuicConnectionConfig) -> Result<Self, ConnectionError> {
        let (sender, receiver) = tokio::sync::mpsc::channel(32);
        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let session = Arc::new(Mutex::new(None));
        let run_session = session.clone();
        thread::Builder::new()
            .name("snowfairy-quic-client".to_owned())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(error) => {
                        let _ =
                            started_tx.send(Err(ConnectionError::Connection(error.to_string())));
                        return;
                    }
                };
                runtime.block_on(session::run(config, receiver, started_tx, run_session));
            })
            .map_err(|error| ConnectionError::Connection(error.to_string()))?;
        match started_rx.recv_timeout(Duration::from_secs(45)) {
            Ok(Ok(workspace)) => Ok(Self {
                inner: Arc::new(ConnectionInner {
                    workspace,
                    session,
                    sender,
                }),
            }),
            Ok(Err(error)) => Err(error),
            _ => Err(ConnectionError::Connection(
                "接続開始がtimeoutしました".to_owned(),
            )),
        }
    }

    pub fn workspace_id(&self) -> &WorkspaceId {
        &self.inner.workspace
    }

    /// 現在の接続で認証済みの Session ID。再接続後は新しい ID になる。
    pub fn session_id(&self) -> Option<SessionId> {
        self.inner
            .session
            .lock()
            .ok()
            .and_then(|session| session.clone())
    }

    pub fn request(&self, body: RequestBody) -> Result<ResponseBody, ConnectionError> {
        let (sender, receiver) = mpsc::sync_channel(1);
        self.inner
            .sender
            .try_send(Command::Request(
                body,
                std::time::Instant::now() + Duration::from_secs(70),
                RequestReply::Sync(sender),
            ))
            .map_err(|_| ConnectionError::Unavailable)?;
        receiver
            .recv_timeout(Duration::from_secs(75))
            .map_err(|_| ConnectionError::Unavailable)?
    }

    /// 接続ごとの購読を作る。同じ接続の全購読へイベントを一斉に配る。
    pub fn subscribe(&self) -> Result<mpsc::Receiver<EventEnvelope>, ConnectionError> {
        let (sender, receiver) = mpsc::sync_channel(1);
        self.inner
            .sender
            .try_send(Command::Subscribe(sender))
            .map_err(|_| ConnectionError::Unavailable)?;
        receiver
            .recv_timeout(Duration::from_secs(75))
            .map_err(|_| ConnectionError::Unavailable)
    }

    /// 接続だけを落とす。次の操作で同じ credential を使って再認証する。
    pub fn disconnect(&self) -> Result<(), ConnectionError> {
        let (sender, receiver) = mpsc::sync_channel(1);
        self.inner
            .sender
            .try_send(Command::Disconnect(sender))
            .map_err(|_| ConnectionError::Unavailable)?;
        receiver
            .recv_timeout(Duration::from_secs(75))
            .map_err(|_| ConnectionError::Unavailable)
    }
}

impl crate::AsyncHostConnection for QuicConnection {
    async fn request(&self, body: RequestBody) -> Result<ResponseBody, String> {
        let (sender, receiver) = tokio::sync::oneshot::channel();
        self.inner
            .sender
            .try_send(Command::Request(
                body,
                std::time::Instant::now() + Duration::from_secs(70),
                RequestReply::Async(sender),
            ))
            .map_err(|_| "Clientの処理待ちが上限に達したか接続が終了しました".to_owned())?;
        receiver
            .await
            .map_err(|_| "Host接続が終了しました".to_owned())?
            .map_err(|error| error.to_string())
    }
}
