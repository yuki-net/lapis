//! loopback callback サーバー。認可コードを 1 回だけ受け取る。

use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    time::{Duration, Instant},
};

use super::{ERROR_HTML, Error, SUCCESS_HTML};

pub(super) fn parse_redirect_uri(value: &str) -> Result<reqwest::Url, Error> {
    let url = reqwest::Url::parse(value)?;
    if url.scheme() != "http"
        || !matches!(url.host_str(), Some("127.0.0.1"))
        || url.port().is_none()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("OIDC redirect URI は http://127.0.0.1:<port>/... で指定してください".into());
    }
    Ok(url)
}

pub(super) fn bind_callback(redirect_uri: &reqwest::Url) -> Result<TcpListener, Error> {
    let port = redirect_uri
        .port()
        .ok_or("OIDC redirect URI に port がありません")?;
    let listener = TcpListener::bind(("127.0.0.1", port))?;
    listener.set_nonblocking(true)?;
    Ok(listener)
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Callback {
    Code(String),
    Error(String),
    Ignore,
}

pub(super) fn wait_for_callback(
    listener: TcpListener,
    path: &str,
    state: &str,
    timeout: Duration,
) -> Result<String, Error> {
    let deadline = Instant::now() + timeout;
    loop {
        match listener.accept() {
            Ok((mut stream, _)) => {
                // listener の non-blocking 設定を accept 後に引き継がない。
                stream.set_nonblocking(false)?;
                let remaining = deadline.saturating_duration_since(Instant::now());
                stream.set_read_timeout(Some(remaining.min(Duration::from_secs(5))))?;
                let target = match read_request_target(&stream, deadline) {
                    Ok(target) => target,
                    Err(_) => {
                        let _ = respond(&mut stream, "400 Bad Request", ERROR_HTML);
                        continue;
                    }
                };
                match parse_callback(&target, path, state) {
                    Callback::Code(code) => {
                        respond(&mut stream, "200 OK", SUCCESS_HTML)?;
                        return Ok(code);
                    }
                    Callback::Error(error) => {
                        let _ = respond(&mut stream, "400 Bad Request", ERROR_HTML);
                        return Err(error.into());
                    }
                    Callback::Ignore => {
                        let _ = respond(&mut stream, "400 Bad Request", ERROR_HTML);
                    }
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::WouldBlock => {
                if Instant::now() >= deadline {
                    return Err("OIDC ログインがtimeoutしました".into());
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(error) => return Err(error.into()),
        }
    }
}

fn read_request_target(stream: &TcpStream, deadline: Instant) -> std::io::Result<String> {
    let mut reader = stream.try_clone()?;
    let head = read_http_head(&mut reader, 8192, deadline)?;
    let request_line = head.split(|byte| *byte == b'\n').next().unwrap_or_default();
    let line = std::str::from_utf8(request_line)
        .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidData, "invalid request"))?;
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let target = parts
        .next()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "missing target"))?
        .to_owned();
    if method != "GET" {
        return Ok("/invalid-method".to_owned());
    }
    Ok(target)
}

/// HTTP のヘッダー終端まで読み切る。読み取りは絶対 deadline で打ち切る。
fn read_http_head(
    reader: &mut impl Read,
    max: usize,
    deadline: Instant,
) -> std::io::Result<Vec<u8>> {
    let mut head = Vec::new();
    let mut chunk = [0u8; 256];
    loop {
        if Instant::now() >= deadline {
            return Err(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "callback timed out",
            ));
        }
        let read = reader.read(&mut chunk)?;
        if read == 0 {
            break;
        }
        head.extend_from_slice(&chunk[..read]);
        if head.windows(4).any(|window| window == b"\r\n\r\n")
            || head.windows(2).any(|window| window == b"\n\n")
        {
            break;
        }
        if head.len() >= max {
            break;
        }
    }
    Ok(head)
}

pub(super) fn parse_callback(target: &str, expected_path: &str, expected_state: &str) -> Callback {
    if !target.starts_with('/') {
        return Callback::Ignore;
    }
    let Ok(url) = reqwest::Url::parse(&format!("http://127.0.0.1{target}")) else {
        return Callback::Ignore;
    };
    if url.path() != expected_path {
        return Callback::Ignore;
    }
    let (mut code, mut state, mut error) = (None, None, None);
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "code" => code = Some(value.into_owned()),
            "state" => state = Some(value.into_owned()),
            "error" => error = Some(value.into_owned()),
            _ => {}
        }
    }
    if state.as_deref() != Some(expected_state) {
        return Callback::Ignore;
    }
    if let Some(error) = error {
        return Callback::Error(format!("IdP がログインを拒否しました: {error}"));
    }
    match code.filter(|value| !value.is_empty()) {
        Some(code) => Callback::Code(code),
        None => Callback::Error("OIDC callback に code がありません".to_owned()),
    }
}

fn respond(stream: &mut TcpStream, status: &str, body: &str) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()
}
