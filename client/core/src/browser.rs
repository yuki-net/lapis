use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

use crate::ClientCore;
use futures_channel::{mpsc, oneshot};
use futures_util::future::{Either, select};
use gloo_timers::future::TimeoutFuture;
use protocol_wire::{
    CURRENT_PROTOCOL, ClientMessage, EventEnvelope, HelloRequest, RequestBody, ResponseBody,
    ServerMessage,
};
use std::pin::pin;
use web_transport_wasm::{RecvStream, SendStream, Session};

mod credentials;

pub use credentials::{
    SavedCredential, WebClientConnectOptions, WebConnection, connect_web_client,
};

use self::credentials::authentication_error;

type Reply<T> = oneshot::Sender<Result<T, String>>;

/// フレームの長さ（4 byte big-endian）+ UTF-8 JSON。Host の QUIC 経路と同じ。
type Frame = Vec<u8>;

fn encode_frame(bytes: &[u8]) -> Frame {
    let mut frame = Vec::with_capacity(4 + bytes.len());
    frame.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    frame.extend_from_slice(bytes);
    frame
}

/// 受信バッファから完成したフレームを取り出す。不足なら `None`。
fn take_frame(buffer: &mut Vec<u8>) -> Option<Vec<u8>> {
    if buffer.len() < 4 {
        return None;
    }
    let length = u32::from_be_bytes([buffer[0], buffer[1], buffer[2], buffer[3]]) as usize;
    if buffer.len() < 4 + length {
        return None;
    }
    let frame = buffer[4..4 + length].to_vec();
    buffer.drain(..4 + length);
    Some(frame)
}

struct Shared {
    core: ClientCore,
    opened: Option<Reply<()>>,
    auth_required: Option<Reply<()>>,
    authentication: Option<Reply<ServerMessage>>,
    events: mpsc::Sender<EventEnvelope>,
    authenticated: bool,
    pairing: bool,
    /// Host が認証応答で割り当てた Session。
    session_id: Option<protocol_wire::SessionId>,
}

impl Shared {
    fn fail(&mut self, message: &str) {
        self.core.disconnect();
        self.authenticated = false;
        if let Some(reply) = self.opened.take() {
            let _ = reply.send(Err(message.into()));
        }
        if let Some(reply) = self.auth_required.take() {
            let _ = reply.send(Err(message.into()));
        }
        if let Some(reply) = self.authentication.take() {
            let _ = reply.send(Err(message.into()));
        }
        self.events.close_channel();
    }
}

/// WebTransport セッションと共通 Client の寿命を一緒に管理する。
///
/// Desktop と同じ長さ付きフレームで `ClientMessage` / `ServerMessage` を運ぶ。
pub struct BrowserConnection {
    session: Session,
    writer: Rc<RefCell<SendStream>>,
    shared: Rc<RefCell<Shared>>,
    events: Option<mpsc::Receiver<EventEnvelope>>,
}

struct RequestGuard {
    shared: Rc<RefCell<Shared>>,
    armed: bool,
}

impl Drop for RequestGuard {
    fn drop(&mut self) {
        if self.armed {
            self.shared.borrow_mut().fail("要求が中断されました");
        }
    }
}

impl BrowserConnection {
    /// 保持中の購読を解除し、接続を明示的に終了する。
    pub fn disconnect(&self) {
        self.shared.borrow_mut().fail("WebTransportが終了しました");
        self.session.close(0, "client disconnected");
    }

    /// 認証応答で Host が割り当てた Session。認証前は `None`。
    pub fn session_id(&self) -> Option<protocol_wire::SessionId> {
        self.shared.borrow().session_id.clone()
    }

    /// 保存済み credential または pairing token で認証する。
    ///
    /// `endpoint` は `https://<host>:<port>/snowfairy` と、Host の証明書 DER の SHA-256。
    /// ブラウザーはこのハッシュと一致する自己署名証明書だけを受け付ける。
    pub async fn connect(
        endpoint: &crate::browser_endpoint::WebTransportEndpoint,
        auth: ClientMessage,
    ) -> Result<(Self, ServerMessage), String> {
        Self::connect_inner(endpoint, None, auth).await
    }

    /// Hello で認証方式を問い合わせてから認証する。
    pub async fn connect_with_hello(
        endpoint: &crate::browser_endpoint::WebTransportEndpoint,
        hello: HelloRequest,
        auth: ClientMessage,
    ) -> Result<(Self, ServerMessage), String> {
        Self::connect_inner(endpoint, Some(hello), auth).await
    }

    async fn connect_inner(
        endpoint: &crate::browser_endpoint::WebTransportEndpoint,
        hello: Option<HelloRequest>,
        auth: ClientMessage,
    ) -> Result<(Self, ServerMessage), String> {
        let pairing = match &auth {
            ClientMessage::Pair(_) => true,
            ClientMessage::Authenticate(_) | ClientMessage::Oidc(_) => false,
            _ => return Err("認証要求が必要です".into()),
        };
        let url = endpoint
            .url
            .parse::<url::Url>()
            .map_err(|_| "WebTransportのURLが不正です")?;
        // 証明書は配布された DER のハッシュだけを信頼する。ルート CA は使わない。
        let client = web_transport_wasm::ClientBuilder::new()
            .with_pooling(false)
            .with_server_certificate_hashes(vec![endpoint.certificate_sha256.clone()]);
        // `Client::connect` の future は Unpin ではないため固定してから待つ。
        let connect = pin!(client.connect(url));
        let session = match select(connect, TimeoutFuture::new(20_000)).await {
            Either::Left((Ok(session), _)) => session,
            Either::Left((Err(_), _)) => return Err("WebTransportに接続できません".into()),
            Either::Right(_) => return Err("WebTransportの接続がtimeoutしました".into()),
        };
        let (send, recv) = session
            .open_bi()
            .await
            .map_err(|_| "WebTransportのstreamを開始できません")?;

        let (opened, wait_open) = oneshot::channel();
        let (auth_required, wait_auth_required) = oneshot::channel();
        let (authentication, wait_auth) = oneshot::channel();
        let (events_tx, events) = mpsc::channel(256);
        let shared = Rc::new(RefCell::new(Shared {
            core: ClientCore::default(),
            opened: Some(opened),
            auth_required: hello.is_some().then_some(auth_required),
            authentication: Some(authentication),
            events: events_tx,
            authenticated: false,
            pairing,
            session_id: None,
        }));
        if let Some(reply) = shared.borrow_mut().opened.take() {
            let _ = reply.send(Ok(()));
        }

        // 受信は接続の寿命と同じ task で回し、切断を購読の失敗として通知する。
        {
            let shared = Rc::downgrade(&shared);
            wasm_bindgen_futures::spawn_local(async move {
                receive_loop(recv, shared).await;
            });
        }

        let connection = Self {
            session,
            writer: Rc::new(RefCell::new(send)),
            shared,
            events: Some(events),
        };
        wait(wait_open, 20_000, "WebTransportの開始がtimeoutしました").await?;
        if let Some(hello) = hello {
            connection
                .send_message(ClientMessage::Hello(hello))
                .await
                .map_err(|error| error.to_string())?;
            wait(
                wait_auth_required,
                10_000,
                "認証方式の取得がtimeoutしました",
            )
            .await?;
        }
        // 認証要求は secret を含むため、送信後にバッファを消す。
        let mut encoded = serde_json::to_vec(&auth).map_err(|_| "認証要求を生成できません")?;
        let result = connection.send_bytes(&encoded).await;
        use zeroize::Zeroize as _;
        encoded.zeroize();
        result.map_err(|_| "認証要求を送信できません")?;
        let response = wait(wait_auth, 30_000, "認証がtimeoutしました").await?;
        Ok((connection, response))
    }

    async fn send_message(&self, message: ClientMessage) -> Result<(), String> {
        let bytes = serde_json::to_vec(&message).map_err(|_| "要求を生成できません")?;
        self.send_bytes(&bytes).await
    }

    async fn send_bytes(&self, bytes: &[u8]) -> Result<(), String> {
        let frame = encode_frame(bytes);
        let mut writer = self.writer.borrow_mut();
        writer
            .write(&frame)
            .await
            .map_err(|_| "要求を送信できません".to_owned())
    }

    pub async fn request(&self, body: RequestBody) -> Result<ResponseBody, String> {
        let (message, reply) = self
            .shared
            .borrow_mut()
            .core
            .begin(body)
            .map_err(|error| error.to_string())?;
        if let Err(error) = self.send_message(message).await {
            self.shared.borrow_mut().fail(&error);
            self.session.close(0, "send failed");
            return Err(error);
        }
        // 送信済み要求のfutureが破棄されたら結果不明の接続を再利用しない。
        let mut guard = RequestGuard {
            shared: self.shared.clone(),
            armed: true,
        };
        let body = match select(reply, TimeoutFuture::new(35_000)).await {
            Either::Left((Ok(Ok(body)), _)) => body,
            _ => {
                self.shared
                    .borrow_mut()
                    .fail("要求が失敗またはtimeoutしました");
                self.session.close(0, "request failed");
                return Err("要求が失敗またはtimeoutしました".into());
            }
        };
        guard.armed = false;
        Ok(body)
    }

    /// 購読受信と要求を独立したtaskで同時に処理する。
    pub fn take_events(&mut self) -> Option<mpsc::Receiver<EventEnvelope>> {
        self.events.take()
    }
}

/// 受信ループ。フレーム単位で `ServerMessage` を取り出し、共通 Client へ渡す。
async fn receive_loop(mut recv: RecvStream, shared: Weak<RefCell<Shared>>) {
    let mut buffer = Vec::new();
    loop {
        let chunk = match recv.read(64 * 1024).await {
            Ok(Some(chunk)) => chunk,
            Ok(None) => break,
            Err(_) => break,
        };
        buffer.extend_from_slice(&chunk);
        while let Some(frame) = take_frame(&mut buffer) {
            let Some(shared) = shared.upgrade() else {
                return;
            };
            let message = match serde_json::from_slice::<ServerMessage>(&frame) {
                Ok(message) => message,
                Err(_) => {
                    shared.borrow_mut().fail("Host応答の形式が不正です");
                    return;
                }
            };
            if let Err(error) = handle_message(&mut shared.borrow_mut(), message) {
                shared.borrow_mut().fail(&error);
                return;
            }
        }
    }
    if let Some(shared) = shared.upgrade() {
        shared.borrow_mut().fail("WebTransportが切断されました");
    }
}

async fn wait<T>(
    reply: oneshot::Receiver<Result<T, String>>,
    timeout_ms: u32,
    error: &str,
) -> Result<T, String> {
    match select(reply, TimeoutFuture::new(timeout_ms)).await {
        Either::Left((Ok(result), _)) => result,
        _ => Err(error.to_owned()),
    }
}

fn handle_message(shared: &mut Shared, message: ServerMessage) -> Result<(), String> {
    if !shared.authenticated {
        if let ServerMessage::AuthRequired(required) = &message {
            if required.methods.is_empty() {
                return Err("認証方式が提示されませんでした".into());
            }
            let reply = shared
                .auth_required
                .take()
                .ok_or("認証方式の提示が重複しました")?;
            let _ = reply.send(Ok(()));
            return Ok(());
        }
        let hello = match &message {
            ServerMessage::Paired(response) if shared.pairing => &response.hello,
            ServerMessage::Authenticated(hello) if !shared.pairing => hello,
            ServerMessage::Error(error) => {
                return Err(authentication_error(error.code.as_str()));
            }
            _ => return Err("認証応答が不正です".into()),
        };
        if hello.protocol != CURRENT_PROTOCOL {
            return Err("protocolが一致しません".into());
        }
        shared
            .core
            .connected()
            .map_err(|_| "Clientを開始できません")?;
        shared.authenticated = true;
        shared.session_id = Some(hello.session_id.clone());
        let reply = shared
            .authentication
            .take()
            .ok_or("認証応答が重複しました")?;
        let _ = reply.send(Ok(message));
        return Ok(());
    }
    if let Some(event) = shared
        .core
        .receive(message)
        .map_err(|_| "Hostとの同期が途切れました")?
    {
        shared
            .events
            .try_send(event)
            .map_err(|_| "イベントが蓄積上限を超えました")?;
    }
    Ok(())
}

impl Drop for BrowserConnection {
    fn drop(&mut self) {
        self.shared.borrow_mut().fail("WebTransportが終了しました");
        self.session.close(0, "client disconnected");
    }
}

impl crate::AsyncHostConnection for BrowserConnection {
    async fn request(&self, body: RequestBody) -> Result<ResponseBody, String> {
        BrowserConnection::request(self, body).await
    }
}
