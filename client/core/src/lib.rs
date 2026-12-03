//! DesktopとWebで共通に使う非同期要求の順序と接続寿命。

use std::collections::HashMap;

use futures_channel::oneshot;
use protocol_wire::{
    ClientMessage, EventEnvelope, EventSequence, RequestBody, RequestEnvelope, RequestId,
    ResponseBody, ServerMessage,
};

pub mod pkce;
pub mod web_capabilities;
pub mod workbench;

#[cfg(not(target_arch = "wasm32"))]
pub mod connection;

#[cfg(target_arch = "wasm32")]
pub mod browser;
#[cfg(target_arch = "wasm32")]
pub mod browser_endpoint;

const MAX_PENDING: usize = 64;

/// DesktopとWebがHostへ非同期要求を送るための共通境界。
/// futureの実行場所は各platformが決める。
pub trait AsyncHostConnection {
    fn request(
        &self,
        body: RequestBody,
    ) -> impl std::future::Future<Output = Result<ResponseBody, String>>;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClientError {
    Disconnected,
    TooManyRequests,
    CounterOverflow,
    Protocol,
    EventGap,
}

impl std::fmt::Display for ClientError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Disconnected => "Hostに接続されていません",
            Self::TooManyRequests => "Hostへの未完了要求が上限に達しました",
            Self::CounterOverflow => "Clientの要求番号が上限に達しました",
            Self::Protocol => "Host応答が要求と一致しません",
            Self::EventGap => "Hostからのイベントが欠落しました",
        })
    }
}

impl std::error::Error for ClientError {}

struct Pending {
    request: RequestEnvelope,
    respond: oneshot::Sender<Result<ResponseBody, ClientError>>,
}

/// Socketの処理は各platformが所有し、この型は要求の照合と失敗を管理する。
#[derive(Default)]
pub struct ClientCore {
    generation: u64,
    next_request: u64,
    connected: bool,
    pending: HashMap<RequestId, Pending>,
    event_sequence: Option<EventSequence>,
    /// 接続中の Workspace。イベント連番の系列が同じかを判定する。
    workspace: Option<String>,
}

impl ClientCore {
    /// 認証が完了してから新しい接続世代を開始する。
    pub fn connected(&mut self) -> Result<(), ClientError> {
        self.disconnect();
        self.generation = self
            .generation
            .checked_add(1)
            .ok_or(ClientError::CounterOverflow)?;
        self.next_request = 0;
        self.connected = true;
        Ok(())
    }

    pub fn begin(
        &mut self,
        body: RequestBody,
    ) -> Result<
        (
            ClientMessage,
            oneshot::Receiver<Result<ResponseBody, ClientError>>,
        ),
        ClientError,
    > {
        if !self.connected {
            return Err(ClientError::Disconnected);
        }
        if self.pending.len() >= MAX_PENDING {
            return Err(ClientError::TooManyRequests);
        }
        self.next_request = self
            .next_request
            .checked_add(1)
            .ok_or(ClientError::CounterOverflow)?;
        let request_id =
            RequestId::try_new(format!("client-{}-{}", self.generation, self.next_request))
                .map_err(|_| ClientError::CounterOverflow)?;
        let request = RequestEnvelope {
            request_id: request_id.clone(),
            body,
        };
        let (respond, receive) = oneshot::channel();
        self.pending.insert(
            request_id,
            Pending {
                request: request.clone(),
                respond,
            },
        );
        Ok((ClientMessage::Request(request), receive))
    }

    /// snapshot取得後は、そのwatermark以下のイベントを適用しない。
    pub fn set_watermark(&mut self, watermark: EventSequence) {
        self.event_sequence = Some(
            self.event_sequence
                .map_or(watermark, |current| current.max(watermark)),
        );
    }

    /// 現在適用済みのイベント watermark。未接続・未受信なら `None`。
    pub fn watermark(&self) -> Option<EventSequence> {
        self.event_sequence
    }

    /// Workspace へ接続したらイベント連番の系列が変わるため、基準を取り直す。
    fn reset_watermark(&mut self) {
        self.event_sequence = None;
    }

    /// Workspace へ接続した結果を反映する。
    ///
    /// イベント連番は Workspace ごとに独立している。接続中の Workspace へ接続し直す
    /// 場合は同じ系列が続くので基準を維持し、系列が変わる場合だけ取り直す。
    fn track_workspace(&mut self, workspace: &str, switched: bool) {
        if switched || self.workspace.as_deref() != Some(workspace) {
            self.reset_watermark();
        }
        self.workspace = Some(workspace.to_owned());
    }

    pub fn receive(
        &mut self,
        message: ServerMessage,
    ) -> Result<Option<EventEnvelope>, ClientError> {
        if !self.connected {
            return Err(ClientError::Disconnected);
        }
        match message {
            ServerMessage::Response(response) => {
                let Some(pending) = self.pending.remove(&response.request_id) else {
                    self.disconnect();
                    return Err(ClientError::Protocol);
                };
                if !response.matches_request(&pending.request) {
                    let _ = pending.respond.send(Err(ClientError::Protocol));
                    self.disconnect();
                    return Err(ClientError::Protocol);
                }
                if matches!(
                    (&pending.request.body, &response.body),
                    (RequestBody::SnapshotResync(request), ResponseBody::SnapshotResync(response))
                        if request.workspace_id != response.snapshot.workspace.workspace_id
                ) {
                    let _ = pending.respond.send(Err(ClientError::Protocol));
                    self.disconnect();
                    return Err(ClientError::Protocol);
                }
                if let ResponseBody::SnapshotResync(snapshot) = &response.body {
                    self.set_watermark(snapshot.snapshot.event_watermark);
                }
                // Workspace へ接続した直後の連番の扱いを決める。切り替えた場合と、
                // close などで購読が一度切れた場合は基準を取り直す。
                match (&pending.request.body, &response.body) {
                    (
                        RequestBody::WorkspaceConnect(_),
                        ResponseBody::WorkspaceConnect(connected),
                    ) => {
                        let switched = self.workspace.as_deref()
                            != Some(connected.workspace.workspace_id.as_str());
                        self.track_workspace(connected.workspace.workspace_id.as_str(), switched);
                    }
                    (RequestBody::WorkspaceClose(_), ResponseBody::WorkspaceClose(_)) => {
                        // 次に接続し直す Workspace の系列は close 中に進み得る。
                        self.workspace = None;
                        self.reset_watermark();
                    }
                    _ => {}
                }
                let _ = pending.respond.send(Ok(response.body));
                Ok(None)
            }
            ServerMessage::Event(event) => {
                // 応答（制御 stream）と event（イベント stream）の順序は保証されない。
                // Workspace 切替の直後に旧 Workspace の event が届いても、連番基準を
                // 動かさず捨てる。捨てないと新 Workspace の連番が欠落と誤認される。
                if let (Some(current), Some(event_workspace)) =
                    (self.workspace.as_deref(), event.body.workspace_id())
                    && current != event_workspace.as_str()
                {
                    return Ok(None);
                }
                if let Some(previous) = self.event_sequence {
                    if event.event_sequence <= previous {
                        return Ok(None);
                    }
                    if previous.checked_next() != Some(event.event_sequence) {
                        self.disconnect();
                        return Err(ClientError::EventGap);
                    }
                }
                self.event_sequence = Some(event.event_sequence);
                Ok(Some(event))
            }
            _ => {
                self.disconnect();
                Err(ClientError::Protocol)
            }
        }
    }

    /// 送信結果が不明な要求は失敗させ、再接続しても自動再送しない。
    pub fn disconnect(&mut self) {
        self.connected = false;
        self.event_sequence = None;
        self.workspace = None;
        for (_, pending) in self.pending.drain() {
            let _ = pending.respond.send(Err(ClientError::Disconnected));
        }
    }
}

impl Drop for ClientCore {
    fn drop(&mut self) {
        self.disconnect();
    }
}

#[cfg(test)]
mod tests;
