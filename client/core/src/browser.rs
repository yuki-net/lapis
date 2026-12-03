use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

use crate::ClientCore;
use futures_channel::{mpsc, oneshot};
use futures_util::StreamExt;
use futures_util::future::{Either, select};
use gloo_timers::future::TimeoutFuture;
use protocol_wire::{
    CURRENT_PROTOCOL, ClientMessage, EventEnvelope, HelloRequest, RequestBody, ResponseBody,
    ServerMessage, WEB_SOCKET_KIND_CONTINUATION, WEB_SOCKET_KIND_WHOLE,
};
use wasm_bindgen::{JsCast, prelude::*};
use web_sys::{BinaryType, CloseEvent, MessageEvent, WebSocket};

mod credentials;

pub use credentials::{
    SavedCredential, WebClientConnectOptions, WebConnection, connect_web_client,
};

use self::credentials::authentication_error;

type Reply<T> = oneshot::Sender<Result<T, String>>;

/// フレームの長さ（4 byte big-endian）+ UTF-8 JSON。Host の QUIC 経路と同じ。
type Frame = Vec<u8>;

/// 受信した WebSocket メッセージの待ち行列。読み出しは接続と同じ task で回す。
const RECEIVE_QUEUE_CAPACITY: usize = 16;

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
    /// 失敗時に閉じる。待機中の応答とイベントだけを閉じても接続は残るため。
    socket: WebSocket,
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
        let _ = self.socket.close();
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

/// JS のイベントハンドラー。接続より長生きさせないため、所有して保持する。
struct Handlers {
    _open: Closure<dyn FnMut(JsValue)>,
    _message: Closure<dyn FnMut(MessageEvent)>,
    _close: Closure<dyn FnMut(CloseEvent)>,
    _error: Closure<dyn FnMut(JsValue)>,
}

/// WebSocket と共通 Client の寿命を一緒に管理する。
///
/// Desktop と同じ長さ付きフレームで `ClientMessage` / `ServerMessage` を運ぶ。Host は
/// 受信メッセージの先頭に `protocol_wire::WEB_SOCKET_KIND_*` を付け、大きなフレームを
/// 分割して送る。受信は kind を見て、分割中ならフレーム長の分だけ組み立てる。
pub struct BrowserConnection {
    socket: WebSocket,
    /// ハンドラーは socket が参照する。drop 時に外してから解放する。
    handlers: RefCell<Option<Handlers>>,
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
        self.shared.borrow_mut().fail("WebSocketが終了しました");
        self.close_socket();
    }

    /// 認証応答で Host が割り当てた Session。認証前は `None`。
    pub fn session_id(&self) -> Option<protocol_wire::SessionId> {
        self.shared.borrow().session_id.clone()
    }

    /// 保存済み credential または pairing token で認証する。
    ///
    /// `endpoint` が持つ `ws://<host>:<port>/snowfairy` へ直接接続する。
    pub async fn connect(
        endpoint: &crate::browser_endpoint::WebEndpoint,
        auth: ClientMessage,
    ) -> Result<(Self, ServerMessage), String> {
        Self::connect_inner(endpoint, None, auth).await
    }

    /// Hello で認証方式を問い合わせてから認証する。
    pub async fn connect_with_hello(
        endpoint: &crate::browser_endpoint::WebEndpoint,
        hello: HelloRequest,
        auth: ClientMessage,
    ) -> Result<(Self, ServerMessage), String> {
        Self::connect_inner(endpoint, Some(hello), auth).await
    }

    async fn connect_inner(
        endpoint: &crate::browser_endpoint::WebEndpoint,
        hello: Option<HelloRequest>,
        auth: ClientMessage,
    ) -> Result<(Self, ServerMessage), String> {
        let pairing = match &auth {
            ClientMessage::Pair(_) => true,
            ClientMessage::Authenticate(_) | ClientMessage::Oidc(_) => false,
            _ => return Err("認証要求が必要です".into()),
        };
        let socket = WebSocket::new(&endpoint.url).map_err(|_| "WebSocketのURLが不正です")?;
        // フレームは ArrayBuffer で受け取る。文字列として解釈させない。
        socket.set_binary_type(BinaryType::Arraybuffer);

        let (opened, wait_open) = oneshot::channel();
        let (auth_required, wait_auth_required) = oneshot::channel();
        let (authentication, wait_auth) = oneshot::channel();
        let (events_tx, events) = mpsc::channel(256);
        let shared = Rc::new(RefCell::new(Shared {
            core: ClientCore::default(),
            socket: socket.clone(),
            opened: Some(opened),
            auth_required: hello.is_some().then_some(auth_required),
            authentication: Some(authentication),
            events: events_tx,
            authenticated: false,
            pairing,
            session_id: None,
        }));

        let (chunks_tx, chunks) = mpsc::channel::<Vec<u8>>(RECEIVE_QUEUE_CAPACITY);
        {
            let shared = Rc::downgrade(&shared);
            wasm_bindgen_futures::spawn_local(async move {
                receive_loop(chunks, shared).await;
            });
        }
        let handlers = install_handlers(&socket, Rc::downgrade(&shared), chunks_tx);
        let connection = Self {
            socket,
            handlers: RefCell::new(Some(handlers)),
            shared,
            events: Some(events),
        };
        wait(wait_open, 20_000, "WebSocketの接続がtimeoutしました").await?;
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
        // WebSocket.send は同期で、ブラウザーのバッファへ積むだけで待たない。
        let frame = js_sys::Uint8Array::from(encode_frame(bytes).as_slice());
        self.socket
            .send_with_array_buffer(&frame.buffer())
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
            self.close_socket();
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
                self.close_socket();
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

    /// ハンドラーを外してから閉じる。切断の通知は `Shared::fail` が担う。
    fn close_socket(&self) {
        self.socket.set_onopen(None);
        self.socket.set_onmessage(None);
        self.socket.set_onerror(None);
        self.socket.set_onclose(None);
        self.handlers.borrow_mut().take();
        let _ = self.socket.close();
    }
}

fn install_handlers(
    socket: &WebSocket,
    shared: Weak<RefCell<Shared>>,
    mut chunks: mpsc::Sender<Vec<u8>>,
) -> Handlers {
    let open = Closure::<dyn FnMut(JsValue)>::new({
        let shared = shared.clone();
        move |_| {
            if let Some(shared) = shared.upgrade() {
                if let Some(reply) = shared.borrow_mut().opened.take() {
                    let _ = reply.send(Ok(()));
                }
            }
        }
    });
    let message = Closure::<dyn FnMut(MessageEvent)>::new({
        let shared = shared.clone();
        move |event: MessageEvent| {
            let Some(shared) = shared.upgrade() else {
                return;
            };
            // ArrayBuffer 以外（text）は wire の形式ではないため切断する。
            let Ok(chunk) = event.data().dyn_into::<js_sys::ArrayBuffer>() else {
                shared.borrow_mut().fail("Host応答の形式が不正です");
                return;
            };
            let bytes = js_sys::Uint8Array::new(&chunk).to_vec();
            if chunks.try_send(bytes).is_err() {
                shared.borrow_mut().fail("イベントが蓄積上限を超えました");
            }
        }
    });
    let close = Closure::<dyn FnMut(CloseEvent)>::new({
        let shared = shared.clone();
        move |_| {
            if let Some(shared) = shared.upgrade() {
                shared.borrow_mut().fail("WebSocketが切断されました");
            }
        }
    });
    let error = Closure::<dyn FnMut(JsValue)>::new(move |_| {
        if let Some(shared) = shared.upgrade() {
            shared.borrow_mut().fail("WebSocketが失敗しました");
        }
    });
    socket.set_onopen(Some(open.as_ref().unchecked_ref()));
    socket.set_onmessage(Some(message.as_ref().unchecked_ref()));
    socket.set_onclose(Some(close.as_ref().unchecked_ref()));
    socket.set_onerror(Some(error.as_ref().unchecked_ref()));
    Handlers {
        _open: open,
        _message: message,
        _close: close,
        _error: error,
    }
}

/// 受信ループ。フレーム単位で `ServerMessage` を取り出し、共通 Client へ渡す。
///
/// Host は先頭 1 byte に kind を付け、`WEB_SOCKET_KIND_CONTINUATION` の間は frame を
/// 分割して送る。分割中は長さ前置の長さに達するまで連結し、完成ごとに渡す。制御応答は
/// `WEB_SOCKET_KIND_WHOLE` で分割の途中に挟まるが、そのまま 1 frame として扱える。
async fn receive_loop(mut chunks: mpsc::Receiver<Vec<u8>>, shared: Weak<RefCell<Shared>>) {
    // 分割中の frame の組み立てバッファ。Host は同時に 1 frame しか分割しない。
    let mut partial = Vec::new();
    while let Some(mut chunk) = chunks.next().await {
        let Some(kind) = chunk.first().copied() else {
            fail(&shared, "Host応答の形式が不正です");
            return;
        };
        chunk.remove(0);
        match kind {
            WEB_SOCKET_KIND_WHOLE => {
                // 1 メッセージに収まった frame。長さの後に余りがあれば wire が壊れている。
                let mut message = chunk;
                let Some(frame) = take_frame(&mut message).filter(|_| message.is_empty()) else {
                    fail(&shared, "Host応答の形式が不正です");
                    return;
                };
                if !deliver(&shared, &frame) {
                    return;
                }
            }
            WEB_SOCKET_KIND_CONTINUATION => {
                partial.extend_from_slice(&chunk);
                while let Some(frame) = take_frame(&mut partial) {
                    if !deliver(&shared, &frame) {
                        return;
                    }
                }
            }
            _ => {
                fail(&shared, "Host応答の形式が不正です");
                return;
            }
        }
    }
    if let Some(shared) = shared.upgrade() {
        shared.borrow_mut().fail("WebSocketが切断されました");
    }
}

/// 完成した frame を共通 Client へ渡す。`false` は接続を終えるべき失敗。
fn deliver(shared: &Weak<RefCell<Shared>>, frame: &[u8]) -> bool {
    let Some(shared) = shared.upgrade() else {
        return false;
    };
    let Ok(message) = serde_json::from_slice::<ServerMessage>(frame) else {
        shared.borrow_mut().fail("Host応答の形式が不正です");
        return false;
    };
    let result = handle_message(&mut shared.borrow_mut(), message);
    if let Err(error) = &result {
        shared.borrow_mut().fail(error);
    }
    result.is_ok()
}

/// 接続を終える失敗を記録する。
fn fail(shared: &Weak<RefCell<Shared>>, message: &str) {
    if let Some(shared) = shared.upgrade() {
        shared.borrow_mut().fail(message);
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
        self.shared.borrow_mut().fail("WebSocketが終了しました");
        self.close_socket();
    }
}

impl crate::AsyncHostConnection for BrowserConnection {
    async fn request(&self, body: RequestBody) -> Result<ResponseBody, String> {
        BrowserConnection::request(self, body).await
    }
}
