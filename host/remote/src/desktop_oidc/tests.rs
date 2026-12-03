use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    time::{Duration, Instant},
};

use super::callback::{Callback, parse_callback, parse_redirect_uri, wait_for_callback};
use super::discovery::{discover_http, validate_endpoint};
use super::exchange::exchange;

#[test]
fn callback_requires_matching_path_and_state() {
    assert_eq!(
        parse_callback("/auth/callback?code=abc&state=s1", "/auth/callback", "s1"),
        Callback::Code("abc".to_owned())
    );
    assert_eq!(
        parse_callback(
            "/auth/callback?code=abc&state=wrong",
            "/auth/callback",
            "s1"
        ),
        Callback::Ignore
    );
    assert_eq!(
        parse_callback("/other?code=abc&state=s1", "/auth/callback", "s1"),
        Callback::Ignore
    );
}

#[test]
fn callback_reports_idp_error_and_missing_code() {
    assert_eq!(
        parse_callback(
            "/auth/callback?error=access_denied&state=s1",
            "/auth/callback",
            "s1"
        ),
        Callback::Error("IdP がログインを拒否しました: access_denied".to_owned())
    );
    assert_eq!(
        parse_callback("/auth/callback?state=s1", "/auth/callback", "s1"),
        Callback::Error("OIDC callback に code がありません".to_owned())
    );
}

#[test]
fn callback_listener_accepts_matching_state() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let client = std::thread::spawn(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        stream
            .write_all(b"GET /auth/callback?code=abc&state=s1 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 200"));
    });
    let code = wait_for_callback(listener, "/auth/callback", "s1", Duration::from_secs(2)).unwrap();
    assert_eq!(code, "abc");
    client.join().unwrap();
}

#[test]
fn callback_accepts_request_sent_after_the_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let client = std::thread::spawn(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        // accept 直後はまだ要求が無い状態を作る。
        std::thread::sleep(Duration::from_millis(250));
        stream
            .write_all(b"GET /auth/callback?code=abc&state=s1 HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        assert!(response.starts_with("HTTP/1.1 200"));
    });
    let code = wait_for_callback(listener, "/auth/callback", "s1", Duration::from_secs(5)).unwrap();
    assert_eq!(code, "abc");
    client.join().unwrap();
}

#[test]
fn slow_request_body_does_not_exceed_the_deadline() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    let client = std::thread::spawn(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).unwrap();
        // 改行を送らずに接続を占有し続ける。
        std::thread::sleep(Duration::from_millis(600));
        let _ = stream.write_all(b"GET /auth/callback?code=abc");
    });
    let started = Instant::now();
    let result = wait_for_callback(listener, "/auth/callback", "s1", Duration::from_millis(300));
    assert!(result.is_err());
    assert!(started.elapsed() < Duration::from_secs(5));
    client.join().unwrap();
}

#[test]
fn endpoints_must_use_https() {
    assert!(validate_endpoint("authorization_endpoint", "http://idp.example/auth", false).is_err());
    assert!(validate_endpoint("token_endpoint", "https://idp.example/token", false).is_ok());
}

#[test]
fn redirect_uri_rejects_remote_hosts() {
    assert!(parse_redirect_uri("http://192.0.2.1:53682/auth/callback").is_err());
    assert!(parse_redirect_uri("http://localhost:53682/auth/callback").is_err());
    assert!(parse_redirect_uri("http://127.0.0.1:53682/auth/callback").is_ok());
}

/// 実 IdP の代わりに discovery / JWKS / token を返す最小の provider。
struct MockProvider {
    base: String,
}

impl MockProvider {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let token = crate::oidc::test_token_for(
            &base,
            "alice",
            jsonwebtoken::get_current_timestamp() + 300,
        );
        let server_base = base.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else {
                    break;
                };
                let Some(request) = read_mock_request(&mut stream) else {
                    continue;
                };
                let (status, body) = match (request.method.as_str(), request.path.as_str()) {
                    ("GET", "/.well-known/openid-configuration") => (
                        "200 OK",
                        serde_json::json!({
                            "issuer": server_base,
                            "authorization_endpoint": format!("{server_base}/authorize"),
                            "token_endpoint": format!("{server_base}/token"),
                            "jwks_uri": format!("{server_base}/jwks"),
                        })
                        .to_string(),
                    ),
                    ("GET", "/jwks") => ("200 OK", crate::oidc::TEST_JWKS.to_owned()),
                    ("POST", "/token")
                        if [
                            "grant_type=authorization_code",
                            "code=code-1",
                            "redirect_uri=http%3A%2F%2F127.0.0.1%3A53682%2Fauth%2Fcallback",
                            "client_id=snowfairy-desktop",
                            "code_verifier=verifier-1",
                        ]
                        .iter()
                        .all(|field| request.body.contains(field)) =>
                    {
                        (
                            "200 OK",
                            serde_json::json!({ "id_token": token }).to_string(),
                        )
                    }
                    ("POST", "/token") => ("400 Bad Request", "{}".to_owned()),
                    _ => ("404 Not Found", "{}".to_owned()),
                };
                let _ = write_mock_response(&mut stream, status, &body);
            }
        });
        Self { base }
    }
}

struct MockRequest {
    method: String,
    path: String,
    body: String,
}

fn read_mock_request(stream: &mut TcpStream) -> Option<MockRequest> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 1024];
    let head_end = loop {
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            return None;
        }
        buffer.extend_from_slice(&chunk[..read]);
        if let Some(index) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break index + 4;
        }
        if buffer.len() > 64 * 1024 {
            return None;
        }
    };
    let head = String::from_utf8_lossy(&buffer[..head_end]).to_string();
    let mut lines = head.split("\r\n");
    let mut request_line = lines.next()?.split_whitespace();
    let method = request_line.next()?.to_owned();
    let path = request_line.next()?.split('?').next()?.to_owned();
    let content_length = lines
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
        .and_then(|(_, value)| value.trim().parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = buffer[head_end..].to_vec();
    while body.len() < content_length {
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read]);
    }
    Some(MockRequest {
        method,
        path,
        body: String::from_utf8_lossy(&body[..body.len().min(content_length)]).to_string(),
    })
}

fn write_mock_response(stream: &mut TcpStream, status: &str, body: &str) -> std::io::Result<()> {
    write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )?;
    stream.flush()
}

#[test]
fn mock_provider_token_is_accepted_after_discovery_and_exchange() {
    let provider = MockProvider::start();
    let discovery = discover_http(&provider.base).unwrap();
    assert_eq!(
        discovery.authorization_endpoint,
        format!("{}/authorize", provider.base)
    );
    assert_eq!(discovery.token_endpoint, format!("{}/token", provider.base));

    let redirect_uri = "http://127.0.0.1:53682/auth/callback";
    let token = exchange(
        &discovery.token_endpoint,
        "snowfairy-desktop",
        "code-1",
        "verifier-1",
        redirect_uri,
    )
    .unwrap();

    let config = crate::oidc::OidcConfig::new(
        provider.base.clone(),
        "snowfairy",
        vec![jsonwebtoken::Algorithm::RS256],
        60,
    )
    .unwrap();
    let verifier =
        crate::oidc::OidcVerifier::from_remote_http(config, format!("{}/jwks", provider.base))
            .unwrap();
    let claims = verifier.verify(token.as_str()).unwrap();
    assert_eq!(claims.subject, "alice");
    assert_eq!(claims.issuer, provider.base);
}
