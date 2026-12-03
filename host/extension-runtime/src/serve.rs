use std::{
    io::{self, BufRead, Write},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

use super::runtime::{Broker, ExtensionRuntime};
use super::*;

/// 1 行 1 request / response。長すぎる入力は処理せず接続を閉じる。
///
/// # Safety
/// 入力は信頼済み Host が所有し、native image を検証してから送ること。
#[cfg(feature = "worker")]
pub unsafe fn serve(
    input: impl BufRead + Send + 'static,
    output: impl Write + Send + 'static,
) -> io::Result<()> {
    let input = Arc::new(Mutex::new(input));
    let output = Arc::new(Mutex::new(output));
    let next_id = AtomicU64::new(1);
    let broker_input = Arc::clone(&input);
    let broker_output = Arc::clone(&output);
    let broker: Broker = Arc::new(move |extension, method, payload| {
        let id = next_id.fetch_add(1, Ordering::Relaxed);
        let call = HostCall {
            kind: "call".into(),
            id,
            extension: extension.into(),
            method: method.into(),
            payload,
        };
        {
            let mut output = broker_output
                .lock()
                .map_err(|_| "能力応答を送信できません".to_owned())?;
            serde_json::to_writer(&mut *output, &call).map_err(|e| e.to_string())?;
            output
                .write_all(b"\n")
                .and_then(|_| output.flush())
                .map_err(|e| e.to_string())?;
        }
        let mut line = Vec::new();
        let mut input = broker_input
            .lock()
            .map_err(|_| "能力応答を取得できません".to_owned())?;
        let read = std::io::Read::take(&mut *input, MAX_LINE_BYTES + 1)
            .read_until(b'\n', &mut line)
            .map_err(|e| e.to_string())?;
        if read == 0 || read as u64 > MAX_LINE_BYTES {
            return Err("能力応答が不正です".into());
        }
        let reply: HostReply =
            serde_json::from_slice(&line).map_err(|_| "能力応答が不正です".to_owned())?;
        if reply.kind != "reply" || reply.id != id {
            return Err("能力応答が一致しません".into());
        }
        reply.result
    });
    let mut runtime = ExtensionRuntime::new().map_err(io::Error::other)?;
    runtime.broker = Some(broker);
    loop {
        let mut line = Vec::new();
        let read = std::io::Read::take(
            &mut *input
                .lock()
                .map_err(|_| io::Error::other("入力 lock 失敗"))?,
            MAX_LINE_BYTES + 1,
        )
        .read_until(b'\n', &mut line)?;
        if read == 0 {
            break;
        }
        if read as u64 > MAX_LINE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "request too large",
            ));
        }
        let (response, shutdown) = match serde_json::from_slice::<Request>(&line) {
            Ok(request) => {
                let shutdown = matches!(request, Request::Shutdown);
                (unsafe { runtime.handle_trusted(request) }, shutdown)
            }
            Err(_) => (
                Response {
                    ok: false,
                    error: Some("invalid request".into()),
                    lifecycle_version: None,
                    pty_version: None,
                    process_info_version: None,
                    dispatch_version: None,
                    native_version: None,
                    result: None,
                },
                false,
            ),
        };
        let mut output = output
            .lock()
            .map_err(|_| io::Error::other("出力 lock 失敗"))?;
        serde_json::to_writer(&mut *output, &response)?;
        output.write_all(b"\n")?;
        output.flush()?;
        if shutdown {
            break;
        }
    }
    Ok(())
}
