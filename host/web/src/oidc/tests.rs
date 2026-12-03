use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::http::{StatusCode, header};
use protocol_types::app_identity::WEB;

use axum::{Router, http::HeaderMap, routing::post};
use serde_json::json;
use tokio::task::JoinHandle;

use super::broker::Pending;
use super::routes::{completion_page, json_for_script, redirect};
use super::*;

fn config() -> WebOidcConfig {
    WebOidcConfig {
        authorization_endpoint: "https://idp.example/authorize".to_owned(),
        token_endpoint: "https://idp.example/token".to_owned(),
        client_id: "snowfairy-web".to_owned(),
        client_secret: None,
        redirect_uri: "https://host.example/auth/oidc/callback".to_owned(),
        scopes: vec!["openid".to_owned(), "profile".to_owned()],
    }
}

fn lookup(values: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let values = values
        .iter()
        .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
        .collect::<HashMap<_, _>>();
    move |name| values.get(name).cloned()
}

fn env_values(token_endpoint: &str) -> Vec<(&'static str, String)> {
    vec![
        (
            "SNOWFAIRY_WEB_OIDC_AUTHORIZATION_ENDPOINT",
            "https://idp.example/authorize".to_owned(),
        ),
        (
            "SNOWFAIRY_WEB_OIDC_TOKEN_ENDPOINT",
            token_endpoint.to_owned(),
        ),
        ("SNOWFAIRY_WEB_OIDC_CLIENT_ID", "snowfairy-web".to_owned()),
        (
            "SNOWFAIRY_WEB_OIDC_REDIRECT_URI",
            "https://host.example/callback".to_owned(),
        ),
    ]
}

fn env_lookup<'a>(values: &'a [(&'static str, String)]) -> impl Fn(&str) -> Option<String> + 'a {
    move |name| {
        values
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| value.clone())
    }
}

#[derive(Clone)]
struct MockResponse {
    status: StatusCode,
    body: String,
}

type Capture = Arc<Mutex<Option<(HeaderMap, String)>>>;

async fn token_server(response: MockResponse) -> (String, Capture, JoinHandle<()>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let captured: Capture = Arc::new(Mutex::new(None));
    let handler_capture = captured.clone();
    let app = Router::new().route(
        "/token",
        post(move |headers: HeaderMap, body: String| {
            let captured = handler_capture.clone();
            let response = response.clone();
            async move {
                *captured.lock().unwrap() = Some((headers, body));
                (
                    response.status,
                    [(header::CONTENT_TYPE, "application/json")],
                    response.body,
                )
            }
        }),
    );
    let task = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (format!("http://{address}/token"), captured, task)
}

#[test]
fn config_debug_redacts_client_secret() {
    let mut config = config();
    config.client_secret = Some("super-secret".to_owned());
    let debug = format!("{config:?}");
    assert!(!debug.contains("super-secret"));
    assert!(debug.contains("[redacted]"));
}

#[test]
fn redirect_is_not_cached() {
    let response = redirect("https://idp.example/authorize?state=x");
    assert_eq!(response.status(), StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
}

#[test]
fn unset_oidc_is_disabled() {
    assert_eq!(WebOidcConfig::from_values(lookup(&[])).unwrap(), None);
}

#[test]
fn partial_config_is_rejected() {
    let error =
        WebOidcConfig::from_values(lookup(&[("SNOWFAIRY_WEB_OIDC_CLIENT_ID", "snowfairy-web")]))
            .unwrap_err();
    assert!(matches!(error, WebOidcError::Missing(_)));
}

#[test]
fn missing_token_endpoint_is_rejected() {
    let error = WebOidcConfig::from_values(lookup(&[
        (
            "SNOWFAIRY_WEB_OIDC_AUTHORIZATION_ENDPOINT",
            "https://idp.example/authorize",
        ),
        ("SNOWFAIRY_WEB_OIDC_CLIENT_ID", "snowfairy-web"),
        (
            "SNOWFAIRY_WEB_OIDC_REDIRECT_URI",
            "https://host.example/callback",
        ),
    ]))
    .unwrap_err();
    assert!(matches!(error, WebOidcError::Missing("token endpoint")));
}

#[test]
fn http_endpoint_is_rejected() {
    let error = WebOidcConfig::from_values(lookup(&[
        (
            "SNOWFAIRY_WEB_OIDC_AUTHORIZATION_ENDPOINT",
            "http://idp.example/authorize",
        ),
        (
            "SNOWFAIRY_WEB_OIDC_TOKEN_ENDPOINT",
            "https://idp.example/token",
        ),
        ("SNOWFAIRY_WEB_OIDC_CLIENT_ID", "snowfairy-web"),
        (
            "SNOWFAIRY_WEB_OIDC_REDIRECT_URI",
            "https://host.example/callback",
        ),
    ]))
    .unwrap_err();
    assert!(matches!(error, WebOidcError::InsecureEndpoint));
}

#[test]
fn http_token_endpoint_is_rejected() {
    let error = WebOidcConfig::from_values(lookup(&[
        (
            "SNOWFAIRY_WEB_OIDC_AUTHORIZATION_ENDPOINT",
            "https://idp.example/authorize",
        ),
        (
            "SNOWFAIRY_WEB_OIDC_TOKEN_ENDPOINT",
            "http://idp.example/token",
        ),
        ("SNOWFAIRY_WEB_OIDC_CLIENT_ID", "snowfairy-web"),
        (
            "SNOWFAIRY_WEB_OIDC_REDIRECT_URI",
            "https://host.example/callback",
        ),
    ]))
    .unwrap_err();
    assert!(matches!(error, WebOidcError::InsecureEndpoint));
}

#[test]
fn empty_client_id_is_rejected() {
    let values = vec![
        (
            "SNOWFAIRY_WEB_OIDC_AUTHORIZATION_ENDPOINT",
            "https://idp.example/authorize".to_owned(),
        ),
        (
            "SNOWFAIRY_WEB_OIDC_TOKEN_ENDPOINT",
            "https://idp.example/token".to_owned(),
        ),
        ("SNOWFAIRY_WEB_OIDC_CLIENT_ID", "  ".to_owned()),
        (
            "SNOWFAIRY_WEB_OIDC_REDIRECT_URI",
            "https://host.example/callback".to_owned(),
        ),
    ];
    let error = WebOidcConfig::from_values(env_lookup(&values)).unwrap_err();
    assert!(matches!(error, WebOidcError::Missing("client id")));
}

#[test]
fn empty_client_secret_is_rejected() {
    let mut values = env_values("https://idp.example/token");
    values.push(("SNOWFAIRY_WEB_OIDC_CLIENT_SECRET", String::new()));
    let error = WebOidcConfig::from_values(env_lookup(&values)).unwrap_err();
    assert!(matches!(error, WebOidcError::Missing("client secret")));
}

#[test]
fn fragment_endpoint_is_rejected() {
    let error = WebOidcConfig::from_values(lookup(&[
        (
            "SNOWFAIRY_WEB_OIDC_AUTHORIZATION_ENDPOINT",
            "https://idp.example/authorize#fragment",
        ),
        (
            "SNOWFAIRY_WEB_OIDC_TOKEN_ENDPOINT",
            "https://idp.example/token",
        ),
        ("SNOWFAIRY_WEB_OIDC_CLIENT_ID", "snowfairy-web"),
        (
            "SNOWFAIRY_WEB_OIDC_REDIRECT_URI",
            "https://host.example/callback",
        ),
    ]))
    .unwrap_err();
    assert!(matches!(error, WebOidcError::FragmentNotAllowed(_)));
}

#[test]
fn newline_endpoint_is_rejected() {
    let error = WebOidcConfig::from_values(lookup(&[
        (
            "SNOWFAIRY_WEB_OIDC_AUTHORIZATION_ENDPOINT",
            "https://idp.example/authorize\n",
        ),
        (
            "SNOWFAIRY_WEB_OIDC_TOKEN_ENDPOINT",
            "https://idp.example/token",
        ),
        ("SNOWFAIRY_WEB_OIDC_CLIENT_ID", "snowfairy-web"),
        (
            "SNOWFAIRY_WEB_OIDC_REDIRECT_URI",
            "https://host.example/callback",
        ),
    ]))
    .unwrap_err();
    assert!(matches!(error, WebOidcError::InvalidUrl(_)));
}

#[test]
fn pending_limit_is_enforced() {
    let broker = OidcBroker::new(config());
    {
        let mut pending = broker.pending.lock().unwrap();
        for index in 0..MAX_PENDING {
            pending.insert(
                format!("state-{index}"),
                Pending {
                    verifier: "a".repeat(43),
                    expires_at: Instant::now() + Duration::from_secs(60),
                },
            );
        }
    }
    assert!(matches!(broker.start(), Err(WebOidcError::TooManyPending)));
}

#[test]
fn start_builds_authorization_url_and_stores_state() {
    let broker = OidcBroker::new(config());
    let url = broker.start().unwrap();
    assert!(url.starts_with("https://idp.example/authorize?"));
    assert!(url.contains("client_id=snowfairy-web"));
    assert!(url.contains("scope=openid%20profile"));
    assert!(url.contains("code_challenge_method=S256"));
    let pending = broker.pending.lock().unwrap();
    assert_eq!(pending.len(), 1);
    let (state, value) = pending.iter().next().unwrap();
    assert!(url.contains(&format!("state={state}")));
    assert!(!value.verifier.is_empty());
}

#[test]
fn take_pending_consumes_state_once() {
    let broker = OidcBroker::new(config());
    broker.start().unwrap();
    let state = {
        let pending = broker.pending.lock().unwrap();
        pending.keys().next().unwrap().clone()
    };
    let verifier = broker.take_pending(&state).unwrap();
    assert_eq!(verifier.len(), 43);
    assert!(matches!(
        broker.take_pending(&state),
        Err(WebOidcError::UnknownState)
    ));
}

#[test]
fn expired_pending_is_rejected_and_removed() {
    let broker = OidcBroker::new(config());
    broker.pending.lock().unwrap().insert(
        "expired".to_owned(),
        Pending {
            verifier: "a".repeat(43),
            expires_at: Instant::now() - Duration::from_secs(1),
        },
    );
    assert!(matches!(
        broker.take_pending("expired"),
        Err(WebOidcError::ExpiredState)
    ));
    assert!(broker.pending.lock().unwrap().is_empty());
}

#[tokio::test]
async fn exchange_posts_pkce_and_returns_id_token() {
    let (endpoint, captured, _task) = token_server(MockResponse {
        status: StatusCode::OK,
        body: json!({ "id_token": "id-token-1" }).to_string(),
    })
    .await;
    let mut config = config();
    config.client_secret = Some("secret-1".to_owned());
    config.token_endpoint = endpoint;
    let broker = OidcBroker::new(config);
    let token = broker.exchange("code-1", "verifier-1").await.unwrap();
    assert_eq!(token, "id-token-1");

    let (headers, body) = captured.lock().unwrap().clone().unwrap();
    assert_eq!(
        headers[header::AUTHORIZATION],
        "Basic c25vd2ZhaXJ5LXdlYjpzZWNyZXQtMQ=="
    );
    let fields = url::form_urlencoded::parse(body.as_bytes())
        .into_owned()
        .collect::<HashMap<_, _>>();
    assert_eq!(fields["grant_type"], "authorization_code");
    assert_eq!(fields["code"], "code-1");
    assert_eq!(fields["code_verifier"], "verifier-1");
    assert_eq!(fields["client_id"], "snowfairy-web");
    assert_eq!(
        fields["redirect_uri"],
        "https://host.example/auth/oidc/callback"
    );
}

#[tokio::test]
async fn public_client_exchange_omits_basic_auth() {
    let (endpoint, captured, _task) = token_server(MockResponse {
        status: StatusCode::OK,
        body: json!({ "id_token": "id-token-1" }).to_string(),
    })
    .await;
    let mut config = config();
    config.token_endpoint = endpoint;
    let broker = OidcBroker::new(config);
    broker.exchange("code-1", "verifier-1").await.unwrap();
    let (headers, _) = captured.lock().unwrap().clone().unwrap();
    assert!(!headers.contains_key(header::AUTHORIZATION));
}

#[tokio::test]
async fn non_success_status_is_rejected() {
    let (endpoint, _, _task) = token_server(MockResponse {
        status: StatusCode::BAD_REQUEST,
        body: json!({ "error": "invalid_grant" }).to_string(),
    })
    .await;
    let mut config = config();
    config.token_endpoint = endpoint;
    let broker = OidcBroker::new(config);
    assert!(matches!(
        broker.exchange("code-1", "verifier-1").await,
        Err(WebOidcError::TokenStatus(400))
    ));
}

#[tokio::test]
async fn token_error_payload_is_rejected() {
    let (endpoint, _, _task) = token_server(MockResponse {
        status: StatusCode::OK,
        body: json!({ "error": "invalid_grant" }).to_string(),
    })
    .await;
    let mut config = config();
    config.token_endpoint = endpoint;
    let broker = OidcBroker::new(config);
    assert!(matches!(
        broker.exchange("code-1", "verifier-1").await,
        Err(WebOidcError::TokenRejected)
    ));
}

#[tokio::test]
async fn missing_id_token_is_rejected() {
    let (endpoint, _, _task) = token_server(MockResponse {
        status: StatusCode::OK,
        body: "{}".to_owned(),
    })
    .await;
    let mut config = config();
    config.token_endpoint = endpoint;
    let broker = OidcBroker::new(config);
    assert!(matches!(
        broker.exchange("code-1", "verifier-1").await,
        Err(WebOidcError::MissingIdToken)
    ));
}

#[tokio::test]
async fn oversized_token_response_is_rejected() {
    let (endpoint, _, _task) = token_server(MockResponse {
        status: StatusCode::OK,
        body: "a".repeat(MAX_TOKEN_RESPONSE + 1),
    })
    .await;
    let mut config = config();
    config.token_endpoint = endpoint;
    let broker = OidcBroker::new(config);
    assert!(matches!(
        broker.exchange("code-1", "verifier-1").await,
        Err(WebOidcError::TokenResponseTooLarge)
    ));
}

#[test]
fn script_json_escapes_html() {
    assert_eq!(
        json_for_script("a</script>&b"),
        "\"a\\u003c/script\\u003e\\u0026b\""
    );
}

#[tokio::test]
async fn completion_page_posts_token_to_the_bridge_origin() {
    let response = completion_page("http://localhost:5173", "id-token-1");
    assert_eq!(response.headers()[header::CACHE_CONTROL], "no-store");
    assert_eq!(response.headers()[header::REFERRER_POLICY], "no-referrer");
    let body = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let body = String::from_utf8(body.to_vec()).unwrap();
    assert!(body.contains(&format!("<title>{} ログイン</title>", WEB.display_name)));
    assert!(body.contains("idToken: \"id-token-1\""));
    assert!(body.contains("window.opener.postMessage(payload, \"http://localhost:5173\")"));
    assert!(body.contains("window.close()"));
}
