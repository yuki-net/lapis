//! Terminal 拡張の版付き DTO（v1）と、クライアント側の出力カーソル・描画器。

pub use protocol_types::terminal_session_api::v1;

#[cfg(any(target_arch = "wasm32", test))]
pub mod web_channel;
#[cfg(any(target_arch = "wasm32", test))]
pub mod web_projection;

/// 各 Terminal の生出力を一度だけ、順番に画面へ適用するための位置。
pub struct OutputCursor {
    id: String,
    offset: u64,
    generation: u64,
    pending: Option<(u64, u32, Option<u64>)>,
}

/// 接続変更・要求取消後の古い応答を判別する。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ReadTicket(u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReadError {
    Pending,
    Stale,
    InvalidRequest,
    InvalidResponse,
    /// 画面を再構築する必要があり、部分的な出力を適用してはいけない。
    OutputLost {
        expected: u64,
        available_from: u64,
    },
}

/// Desktop のネイティブ描画器。通信と process は拡張側が所有する。
#[cfg(not(target_arch = "wasm32"))]
pub struct NativeRenderer {
    cursor: OutputCursor,
    engine: protocol_terminal_renderer::TerminalEngine,
}

#[cfg(not(target_arch = "wasm32"))]
pub struct NativeOutput {
    pub delta: Option<protocol_types::terminal::TerminalDelta>,
    pub exit: Option<v1::Exit>,
    pub read_error: Option<String>,
    pub write_error: Option<String>,
    pub owner: Option<String>,
}

/// Web でも利用できる描画器と、順序を検証する出力位置。
pub struct PortableRenderer {
    cursor: OutputCursor,
    engine: protocol_terminal_renderer::portable::Renderer,
}

pub struct PortableOutput {
    pub screen: protocol_types::terminal::TerminalScreen,
    pub reply: Vec<u8>,
    pub exit: Option<v1::Exit>,
    pub read_error: Option<String>,
    pub write_error: Option<String>,
    pub owner: Option<String>,
}

impl PortableRenderer {
    pub fn new(id: String, size: protocol_types::terminal::TerminalSize) -> Result<Self, String> {
        Self::with_pty(id, size, v1::PtyFlavor::Posix)
    }

    pub fn with_pty(
        id: String,
        size: protocol_types::terminal::TerminalSize,
        pty: v1::PtyFlavor,
    ) -> Result<Self, String> {
        Ok(Self {
            cursor: OutputCursor::new(id),
            engine: protocol_terminal_renderer::portable::Renderer::with_conpty(
                size,
                pty == v1::PtyFlavor::Conpty,
            )?,
        })
    }

    pub fn begin(
        &mut self,
        max_bytes: u32,
        timeout_ms: u32,
    ) -> Result<(ReadTicket, v1::ReadRequest), ReadError> {
        self.cursor.begin(max_bytes, timeout_ms)
    }

    pub fn cancel(&mut self) {
        self.cursor.cancel();
    }

    pub fn accept(
        &mut self,
        ticket: ReadTicket,
        output: v1::ReadResponse,
    ) -> Result<PortableOutput, ReadError> {
        let output = self.cursor.accept(ticket, output)?;
        let reply = self.engine.process(&output.bytes);
        let screen = self.engine.snapshot();
        self.cursor.commit(ticket)?;
        Ok(PortableOutput {
            screen,
            reply,
            exit: output.exit,
            read_error: output.read_error,
            write_error: output.write_error,
            owner: output.owner,
        })
    }

    pub fn resize(
        &mut self,
        size: protocol_types::terminal::TerminalSize,
    ) -> Result<protocol_types::terminal::TerminalScreen, String> {
        self.engine.resize(size)?;
        Ok(self.engine.snapshot())
    }

    pub fn input(
        &self,
        input: &protocol_types::terminal::TerminalInput,
    ) -> Result<Vec<u8>, String> {
        self.engine.input(input)
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl NativeRenderer {
    /// writer は非同期に Host へ送る入力キューとする。
    pub fn new(
        id: String,
        size: protocol_types::terminal::TerminalSize,
        writer: Box<dyn std::io::Write + Send>,
        pty_flavor: v1::PtyFlavor,
    ) -> Self {
        Self {
            cursor: OutputCursor::new(id),
            engine: protocol_terminal_renderer::TerminalEngine::with_conpty_quirks(
                size,
                writer,
                pty_flavor == v1::PtyFlavor::Conpty,
            ),
        }
    }

    pub fn begin(
        &mut self,
        max_bytes: u32,
        timeout_ms: u32,
    ) -> Result<(ReadTicket, v1::ReadRequest), ReadError> {
        self.cursor.begin(max_bytes, timeout_ms)
    }

    pub fn cancel(&mut self) {
        self.cursor.cancel();
    }

    pub fn accept(
        &mut self,
        ticket: ReadTicket,
        output: v1::ReadResponse,
    ) -> Result<NativeOutput, ReadError> {
        let output = self.cursor.accept(ticket, output)?;
        let delta = if output.bytes.is_empty() {
            None
        } else {
            Some(self.engine.process(&output.bytes))
        };
        self.cursor.commit(ticket)?;
        Ok(NativeOutput {
            delta,
            exit: output.exit,
            read_error: output.read_error,
            write_error: output.write_error,
            owner: output.owner,
        })
    }

    pub fn snapshot(&self) -> &protocol_types::terminal::TerminalScreen {
        self.engine.snapshot()
    }

    pub fn resize(
        &mut self,
        size: protocol_types::terminal::TerminalSize,
    ) -> protocol_types::terminal::TerminalDelta {
        self.engine.resize(size)
    }

    pub fn input(
        &mut self,
        input: &protocol_types::terminal::TerminalInput,
    ) -> Result<(), protocol_types::terminal::TerminalError> {
        self.engine.input(input)
    }

    pub fn take_write_failures(&self) -> impl Iterator<Item = String> + '_ {
        self.engine.take_failures()
    }
}

impl std::fmt::Display for ReadError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Pending => formatter.write_str("Terminal の出力取得は既に実行中です"),
            Self::Stale => formatter.write_str("古い Terminal の出力を破棄しました"),
            Self::InvalidRequest => formatter.write_str("Terminal の出力取得条件が不正です"),
            Self::InvalidResponse => formatter.write_str("Terminal の出力応答が不正です"),
            Self::OutputLost {
                expected,
                available_from,
            } => write!(
                formatter,
                "Terminal の出力が欠落しました: {expected}..{available_from}"
            ),
        }
    }
}

impl OutputCursor {
    pub fn new(id: String) -> Self {
        Self {
            id,
            offset: 0,
            generation: 0,
            pending: None,
        }
    }

    pub fn offset(&self) -> u64 {
        self.offset
    }

    pub fn begin(
        &mut self,
        max_bytes: u32,
        timeout_ms: u32,
    ) -> Result<(ReadTicket, v1::ReadRequest), ReadError> {
        if self.pending.is_some() {
            return Err(ReadError::Pending);
        }
        if max_bytes == 0 || max_bytes > v1::MAX_READ_BYTES || timeout_ms > v1::MAX_READ_WAIT_MS {
            return Err(ReadError::InvalidRequest);
        }
        self.generation = self.generation.wrapping_add(1);
        self.pending = Some((self.generation, max_bytes, None));
        Ok((
            ReadTicket(self.generation),
            v1::ReadRequest {
                id: self.id.clone(),
                offset: self.offset,
                max_bytes,
                timeout_ms,
            },
        ))
    }

    /// 未完了要求を無効にする。表示済みの出力位置は保持する。
    pub fn cancel(&mut self) {
        self.pending = None;
    }

    /// 応答を検証する。画面への反映後に commit が必要。
    pub fn accept(
        &mut self,
        ticket: ReadTicket,
        output: v1::ReadResponse,
    ) -> Result<v1::ReadResponse, ReadError> {
        let Some((generation, max_bytes, ready)) = self.pending else {
            return Err(ReadError::Stale);
        };
        if generation != ticket.0 || ready.is_some() {
            return Err(ReadError::Stale);
        }
        self.pending = None;
        if let Some(available_from) = output.lost_before {
            if available_from <= self.offset
                || output.bytes.len() > max_bytes as usize
                || available_from.checked_add(output.bytes.len() as u64) != Some(output.next)
            {
                return Err(ReadError::InvalidResponse);
            }
            return Err(ReadError::OutputLost {
                expected: self.offset,
                available_from,
            });
        }
        let next = self
            .offset
            .checked_add(output.bytes.len() as u64)
            .ok_or(ReadError::InvalidResponse)?;
        if output.next != next || output.bytes.len() > max_bytes as usize {
            return Err(ReadError::InvalidResponse);
        }
        self.pending = Some((generation, max_bytes, Some(next)));
        Ok(output)
    }

    /// 検証済みの出力を描画状態へ反映できたときだけ位置を確定する。
    pub fn commit(&mut self, ticket: ReadTicket) -> Result<(), ReadError> {
        match self.pending {
            Some((generation, _, Some(next))) if generation == ticket.0 => {
                self.offset = next;
                self.pending = None;
                Ok(())
            }
            _ => Err(ReadError::Stale),
        }
    }

    pub fn ready(&self, ticket: ReadTicket) -> bool {
        matches!(self.pending, Some((generation, _, Some(_))) if generation == ticket.0)
    }

    pub fn discard(&mut self, ticket: ReadTicket) -> Result<(), ReadError> {
        if !matches!(self.pending, Some((generation, _, _)) if generation == ticket.0) {
            return Err(ReadError::Stale);
        }
        self.pending = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests;
