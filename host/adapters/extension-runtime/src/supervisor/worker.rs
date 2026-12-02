use std::{
    io::{BufRead, BufReader, Read, Write},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

use crate::{DISPATCH_VERSION, HostCall, HostReply, LIFECYCLE_VERSION, Request, Response};

use super::{HostCallHandler, POLL, RESPONSE_LIMIT, TERMINATION_TIMEOUT};

pub(super) struct Worker {
    pub(super) child: Child,
    requests: mpsc::Sender<Vec<u8>>,
    responses: mpsc::Receiver<Result<WorkerEvent, String>>,
    pub(super) active: Vec<String>,
    pub(super) supports_dispatch: bool,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum WorkerEvent {
    Call(HostCall),
    Response(Response),
}

impl Worker {
    pub(super) fn handshake(&mut self, cancelled: Option<&AtomicBool>) -> Result<Response, String> {
        let response = self.request(
            Request::Handshake,
            Duration::from_secs(3),
            cancelled,
            None,
            None,
        )?;
        if response.ok && response.lifecycle_version.as_deref() == Some(LIFECYCLE_VERSION) {
            self.supports_dispatch = response.dispatch_version.as_deref() == Some(DISPATCH_VERSION);
            Ok(response)
        } else {
            Err("拡張ホストのライフサイクル契約が一致しません".to_owned())
        }
    }
    pub(super) fn spawn(executable: &Path) -> Result<Self, String> {
        let mut command = Command::new(executable);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            command.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let mut child = command
            .spawn()
            .map_err(|error| format!("拡張ホストを起動できません: {error}"))?;
        let mut stdin = child
            .stdin
            .take()
            .ok_or("拡張ホストの入力を取得できません")?;
        let stdout = child
            .stdout
            .take()
            .ok_or("拡張ホストの出力を取得できません")?;
        let (requests, input) = mpsc::channel::<Vec<u8>>();
        thread::spawn(move || {
            for bytes in input {
                if stdin.write_all(&bytes).and_then(|_| stdin.flush()).is_err() {
                    break;
                }
            }
        });
        let (output, responses) = mpsc::channel();
        thread::spawn(move || {
            let mut stdout = BufReader::new(stdout);
            loop {
                let mut line = Vec::new();
                let result = match (&mut stdout)
                    .take(RESPONSE_LIMIT + 1)
                    .read_until(b'\n', &mut line)
                {
                    Ok(0) => break,
                    Ok(size) if size as u64 <= RESPONSE_LIMIT => {
                        serde_json::from_slice::<WorkerEvent>(&line)
                            .map_err(|_| "拡張ホストの応答が不正です".to_owned())
                    }
                    Ok(_) => Err("拡張ホストの応答が大きすぎます".to_owned()),
                    Err(error) => Err(error.to_string()),
                };
                let failed = result.is_err();
                if output.send(result).is_err() || failed {
                    break;
                }
            }
        });
        Ok(Self {
            child,
            requests,
            responses,
            active: Vec::new(),
            supports_dispatch: false,
        })
    }

    pub(super) fn request(
        &mut self,
        request: Request,
        timeout: Duration,
        cancelled: Option<&AtomicBool>,
        handler: Option<&dyn HostCallHandler>,
        invoking: Option<&str>,
    ) -> Result<Response, String> {
        let context = match &request {
            Request::Dispatch { context, .. } => Some(context.clone()),
            _ => None,
        };
        let mut bytes = serde_json::to_vec(&request).map_err(|error| error.to_string())?;
        bytes.push(b'\n');
        self.requests
            .send(bytes)
            .map_err(|_| "拡張ホストへ送信できません".to_owned())?;
        let deadline = Instant::now() + timeout;
        loop {
            if cancelled.is_some_and(|cancelled| cancelled.load(Ordering::Acquire)) {
                return Err("拡張ホストの停止が要求されました".to_owned());
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return Err("拡張ホストが応答しません".to_owned());
            }
            match self.responses.recv_timeout(remaining.min(POLL)) {
                Ok(Ok(WorkerEvent::Response(response))) => return Ok(response),
                Ok(Ok(WorkerEvent::Call(call))) => {
                    let result = if call.kind != "call" || invoking != Some(call.extension.as_str())
                    {
                        Err("能力呼び出しの所有者が一致しません".into())
                    } else if let Some(handler) = handler {
                        handler.call_in_context(
                            &call.extension,
                            &call.method,
                            call.payload,
                            context.as_ref(),
                        )
                    } else {
                        Err("Host capability unavailable".into())
                    };
                    let reply = HostReply {
                        kind: "reply".into(),
                        id: call.id,
                        result,
                    };
                    let mut bytes =
                        serde_json::to_vec(&reply).map_err(|error| error.to_string())?;
                    bytes.push(b'\n');
                    self.requests
                        .send(bytes)
                        .map_err(|_| "能力応答を送信できません".to_owned())?;
                }
                Ok(Err(error)) => return Err(error),
                Err(mpsc::RecvTimeoutError::Timeout) => continue,
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    return Err("拡張ホストが切断されました".to_owned());
                }
            }
        }
    }

    pub(super) fn shutdown(&mut self, handler: Option<&dyn HostCallHandler>) {
        for id in std::mem::take(&mut self.active) {
            let _ = self.request(
                Request::Deactivate { id: id.clone() },
                Duration::from_millis(500),
                None,
                handler,
                Some(&id),
            );
        }
        let _ = self.request(
            Request::Shutdown,
            Duration::from_millis(500),
            None,
            None,
            None,
        );
        self.terminate();
    }

    fn terminate(&mut self) {
        let _ = self.child.kill();
        let deadline = Instant::now() + TERMINATION_TIMEOUT;
        loop {
            match self.child.try_wait() {
                Ok(Some(_)) | Err(_) => break,
                Ok(None) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(10));
                }
                Ok(None) => break,
            }
        }
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.terminate();
    }
}
