//! ClientとHostが共用する接続識別子。

/// Web ページ配信（`snowfairy-web`）の既定ポート。待受の既定値と一致させる。
pub const WEB_PAGE_PORT: u16 = 4747;
pub const REMOTE_QUIC_PROTOCOL: &[u8] = b"snowfairy.v0";

/// Web の接続先の scheme と path。Host は TLS 終端を持たないため `ws` を使う。
pub const WEB_SOCKET_SCHEME: &str = "ws";
pub const WEB_SOCKET_PATH: &str = "/snowfairy";

/// Host から Client への WebSocket メッセージの先頭 1 byte。
///
/// 単一の TCP でイベントが要求応答を詰まらせないよう、大きな frame は分割して送り、
/// 区切りの間へ制御フレームを差し込む。差し込まれた frame を分割中の frame と
/// 取り違えないように、メッセージごとにどちらかを示す。
///
/// - `WEB_SOCKET_KIND_WHOLE`: payload 全体が完全な 1 frame（4 byte 長 + UTF-8 JSON）。
/// - `WEB_SOCKET_KIND_CONTINUATION`: 分割中の frame の続き。長さの分だけ溜まるまで連結する。
///
/// Client から Host へは分割しないため、この byte は付けない。
pub const WEB_SOCKET_KIND_WHOLE: u8 = 0;
pub const WEB_SOCKET_KIND_CONTINUATION: u8 = 1;

/// 受信した WebSocket メッセージから、長さ前置のフレームを組み立てる。
///
/// kind が `WEB_SOCKET_KIND_WHOLE` のメッセージはそのまま 1 frame、
/// `WEB_SOCKET_KIND_CONTINUATION` のメッセージは長さの分だけ連結して完成ごとに返す。
/// 制御応答は分割の途中でも完全な frame として届くため、組み立て中の frame を壊さない。
#[derive(Default)]
pub struct WebSocketFrames {
    /// 分割中の frame。Host は同時に 1 frame しか分割しない。
    partial: Vec<u8>,
}

impl WebSocketFrames {
    /// メッセージを 1 つ渡し、完成した frame を返す。
    pub fn push(&mut self, message: &[u8]) -> Result<Vec<Vec<u8>>, WebSocketFrameError> {
        let (&kind, payload) = message
            .split_first()
            .ok_or(WebSocketFrameError::MissingKind)?;
        let mut frames = Vec::new();
        match kind {
            WEB_SOCKET_KIND_WHOLE => frames.push(whole_frame(payload)?),
            WEB_SOCKET_KIND_CONTINUATION => {
                self.partial.extend_from_slice(payload);
                while let Some(frame) = take_frame(&mut self.partial) {
                    frames.push(frame);
                }
            }
            other => return Err(WebSocketFrameError::UnknownKind(other)),
        }
        Ok(frames)
    }
}

/// `WebSocketFrames` が受け付けないメッセージ。wire が壊れていることを意味する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebSocketFrameError {
    /// kind byte がない。
    MissingKind,
    /// 定義していない kind。
    UnknownKind(u8),
    /// 完全な frame が長さ前置の長さに満たない。
    Incomplete,
    /// 完全な frame の後ろに余りの byte がある。
    TrailingBytes,
}

/// 長さ前置の 1 frame から payload を取り出す。
fn whole_frame(payload: &[u8]) -> Result<Vec<u8>, WebSocketFrameError> {
    if payload.len() < 4 {
        return Err(WebSocketFrameError::Incomplete);
    }
    let length = u32::from_be_bytes([payload[0], payload[1], payload[2], payload[3]]) as usize;
    if payload.len() < 4 + length {
        return Err(WebSocketFrameError::Incomplete);
    }
    if payload.len() > 4 + length {
        return Err(WebSocketFrameError::TrailingBytes);
    }
    Ok(payload[4..].to_vec())
}

/// 受信バッファから完成した frame を取り出す。不足なら `None`。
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

/// ブラウザーが WebSocket の接続先を組み立てるための非機密情報。
///
/// 接続先は invite v2 の fragment が持ち、ページはそれをここへ渡す。token や
/// Workspace ID は含めない。認証は pairing / credential が担う。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebEndpoint {
    /// Host の WebSocket の URL。`ws://<host>:<port>/snowfairy` の形。
    pub url: String,
}

impl WebEndpoint {
    /// invite v2 の `host:port` から組み立てる。
    pub fn from_host(host: &str) -> Result<Self, String> {
        if !crate::invite::valid_host_port(host) {
            return Err("接続先の host:port が不正です".into());
        }
        Ok(Self {
            url: format!("{WEB_SOCKET_SCHEME}://{host}{WEB_SOCKET_PATH}"),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn length_prefixed(body: &[u8]) -> Vec<u8> {
        let mut frame = Vec::with_capacity(4 + body.len());
        frame.extend_from_slice(&(body.len() as u32).to_be_bytes());
        frame.extend_from_slice(body);
        frame
    }

    fn with_kind(kind: u8, payload: &[u8]) -> Vec<u8> {
        let mut message = Vec::with_capacity(1 + payload.len());
        message.push(kind);
        message.extend_from_slice(payload);
        message
    }

    fn continuation(payload: &[u8]) -> Vec<u8> {
        with_kind(WEB_SOCKET_KIND_CONTINUATION, payload)
    }

    #[test]
    fn a_whole_message_is_one_frame() {
        let mut frames = WebSocketFrames::default();
        assert_eq!(
            frames.push(&with_kind(
                WEB_SOCKET_KIND_WHOLE,
                &length_prefixed(b"reply")
            )),
            Ok(vec![b"reply".to_vec()])
        );
    }

    #[test]
    fn a_split_frame_is_assembled_across_messages() {
        let body = vec![b'a'; 40];
        let frame = length_prefixed(&body);
        let mut frames = WebSocketFrames::default();
        assert_eq!(frames.push(&continuation(&frame[..16])), Ok(Vec::new()));
        assert_eq!(frames.push(&continuation(&frame[16..])), Ok(vec![body]));
    }

    /// 分割中の frame の区切りへ制御応答が挟まっても、応答は独立した frame として
    /// 届き、組み立て中の frame は壊れない。
    #[test]
    fn a_control_frame_inside_a_split_frame_is_not_appended_to_it() {
        let body = vec![b'a'; 40];
        let frame = length_prefixed(&body);
        let control = length_prefixed(b"reply");
        let mut frames = WebSocketFrames::default();
        assert_eq!(frames.push(&continuation(&frame[..16])), Ok(Vec::new()));
        assert_eq!(
            frames.push(&with_kind(WEB_SOCKET_KIND_WHOLE, &control)),
            Ok(vec![b"reply".to_vec()])
        );
        assert_eq!(frames.push(&continuation(&frame[16..])), Ok(vec![body]));
    }

    #[test]
    fn an_unknown_kind_is_rejected() {
        let mut frames = WebSocketFrames::default();
        assert_eq!(
            frames.push(&with_kind(9, b"reply")),
            Err(WebSocketFrameError::UnknownKind(9))
        );
        assert_eq!(frames.push(&[]), Err(WebSocketFrameError::MissingKind));
    }

    #[test]
    fn a_whole_message_must_hold_exactly_one_frame() {
        let mut frames = WebSocketFrames::default();
        let mut long = length_prefixed(b"reply");
        long.push(b'x');
        assert_eq!(
            frames.push(&with_kind(WEB_SOCKET_KIND_WHOLE, &long)),
            Err(WebSocketFrameError::TrailingBytes)
        );
        assert_eq!(
            frames.push(&with_kind(
                WEB_SOCKET_KIND_WHOLE,
                &length_prefixed(b"reply")[..8]
            )),
            Err(WebSocketFrameError::Incomplete)
        );
    }
}
