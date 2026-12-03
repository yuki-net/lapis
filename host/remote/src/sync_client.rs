use crate::{
    AuthenticateRequest, ClientMessage, CredentialHandle, PairRequest, QuicClient, RemoteLimits,
    ServerMessage,
};
use host_runtime::{BackendEventReceiver, BackendServiceError};
use protocol_wire::*;
use rustls::pki_types::CertificateDer;
use std::{
    net::SocketAddr,
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};
use tokio::time::timeout;
use zeroize::Zeroizing;

type Error = Box<dyn std::error::Error + Send + Sync>;

/// Hostへ提示する認証材料。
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
    /// 招待はこの一回だけ交換し、再接続には発行済みcredentialを使う。
    pub async fn pair(
        address: SocketAddr,
        server_name: String,
        certificate: CertificateDer<'static>,
        hello: HelloRequest,
        workspace_id: Option<WorkspaceId>,
        token: &[u8; 32],
    ) -> Result<Self, Error> {
        let mut client = QuicClient::connect(
            address,
            &server_name,
            certificate.clone(),
            RemoteLimits::default(),
        )
        .await?;
        client
            .send(&ClientMessage::Pair(PairRequest::new(hello.clone(), token)))
            .await?;
        let message = timeout(Duration::from_secs(10), client.recv()).await??;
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
    /// 接続は close packet を送ってから破棄する。
    pub async fn verify(&self) -> Result<HelloResponse, Error> {
        let (client, hello) = self.authenticate().await?;
        client.shutdown().await;
        Ok(hello)
    }

    async fn authenticate(&self) -> Result<(QuicClient, HelloResponse), Error> {
        let mut client = QuicClient::connect(
            self.address,
            &self.server_name,
            self.certificate.clone(),
            RemoteLimits::default(),
        )
        .await?;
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
        client.send(&message).await?;
        let message = timeout(Duration::from_secs(10), client.recv()).await??;
        match message {
            ServerMessage::Authenticated(hello) if hello.protocol == CURRENT_PROTOCOL => {
                Ok((client, hello))
            }
            ServerMessage::Error(error) => Err(authentication_error(error.code.as_str()).into()),
            _ => Err("Hostの認証が拒否されました".into()),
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

/// 同期portの呼出元はDesktopの機能worker。UI threadから呼ばない。
/// socket・購読の寿命はこのworkerだけが所有し、DropでPTYを終了しない。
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
    Subscribe(mpsc::SyncSender<BackendEventReceiver>),
    Disconnect(mpsc::SyncSender<()>),
}

enum RequestReply {
    Sync(mpsc::SyncSender<Result<ResponseBody, BackendServiceError>>),
    Async(tokio::sync::oneshot::Sender<Result<ResponseBody, BackendServiceError>>),
}

impl RequestReply {
    fn is_cancelled(&self) -> bool {
        match self {
            Self::Sync(_) => false,
            Self::Async(sender) => sender.is_closed(),
        }
    }

    fn send(self, result: Result<ResponseBody, BackendServiceError>) {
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
    pub fn connect(config: QuicConnectionConfig) -> Result<Self, BackendServiceError> {
        let (sender, receiver) = tokio::sync::mpsc::channel(32);
        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let session = Arc::new(Mutex::new(None));
        let run_session = session.clone();
        thread::Builder::new()
            .name("lapis-quic-client".to_owned())
            .spawn(move || {
                let runtime = match tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                {
                    Ok(runtime) => runtime,
                    Err(_) => {
                        let _ = started_tx.send(Err(BackendServiceError::Unavailable));
                        return;
                    }
                };
                runtime.block_on(run(config, receiver, started_tx, run_session));
            })
            .map_err(BackendServiceError::ThreadSpawn)?;
        match started_rx.recv_timeout(Duration::from_secs(45)) {
            Ok(Ok(workspace)) => Ok(Self {
                inner: Arc::new(ConnectionInner {
                    workspace,
                    session,
                    sender,
                }),
            }),
            Ok(Err(error)) => Err(error),
            _ => Err(BackendServiceError::Connection(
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
    pub fn request(&self, body: RequestBody) -> Result<ResponseBody, BackendServiceError> {
        let (sender, receiver) = mpsc::sync_channel(1);
        self.inner
            .sender
            .try_send(Command::Request(
                body,
                std::time::Instant::now() + Duration::from_secs(70),
                RequestReply::Sync(sender),
            ))
            .map_err(|_| BackendServiceError::Unavailable)?;
        receiver
            .recv_timeout(Duration::from_secs(75))
            .map_err(|_| BackendServiceError::Unavailable)?
    }
    pub fn subscribe(&self) -> Result<BackendEventReceiver, BackendServiceError> {
        let (sender, receiver) = mpsc::sync_channel(1);
        self.inner
            .sender
            .try_send(Command::Subscribe(sender))
            .map_err(|_| BackendServiceError::Unavailable)?;
        receiver
            .recv_timeout(Duration::from_secs(75))
            .map_err(|_| BackendServiceError::Unavailable)
    }
    /// 接続だけを落とす。次の操作で同じcredentialを使って再認証する。
    pub fn disconnect(&self) -> Result<(), BackendServiceError> {
        let (sender, receiver) = mpsc::sync_channel(1);
        self.inner
            .sender
            .try_send(Command::Disconnect(sender))
            .map_err(|_| BackendServiceError::Unavailable)?;
        receiver
            .recv_timeout(Duration::from_secs(75))
            .map_err(|_| BackendServiceError::Unavailable)
    }
}

impl client_core::AsyncHostConnection for QuicConnection {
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

mod session;
#[cfg(test)]
mod tests;

use session::run;
