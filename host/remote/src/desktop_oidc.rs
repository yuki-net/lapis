//! Desktop 向け OIDC Authorization Code + PKCE ログイン。
//!
//! Host の `AuthRequired.oidc` から IdP 設定を取得し、システムブラウザーと
//! loopback callback で ID Token を受け取る。Token は呼出側が保護保存する。

use std::time::Duration;

use client_core::pkce::{Pkce, authorization_url};
use protocol_wire::{AuthRequired, ClientMessage, HelloRequest, ServerMessage, WorkspaceId};
use rustls::pki_types::CertificateDer;
use zeroize::Zeroizing;

mod callback;
mod discovery;
mod exchange;
#[cfg(test)]
mod tests;

use callback::{bind_callback, parse_redirect_uri, wait_for_callback};
use discovery::discover;
use exchange::{exchange, open_browser};

type Error = Box<dyn std::error::Error + Send + Sync>;

const MAX_DISCOVERY: usize = 64 * 1024;
const MAX_TOKEN_RESPONSE: usize = 1024 * 1024;
const AUTH_TIMEOUT: Duration = Duration::from_secs(10);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(300);
const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(30);

const SUCCESS_HTML: &str = "<!doctype html><meta charset=\"utf-8\"><title>Snowfairy</title><p>ログインが完了しました。Snowfairy に戻ってください。</p>";
const ERROR_HTML: &str = "<!doctype html><meta charset=\"utf-8\"><title>Snowfairy</title><p>ログインできませんでした。Snowfairy に戻ってやり直してください。</p>";

/// Desktop の OIDC ログイン入力。
pub struct DesktopOidcLogin {
    pub address: std::net::SocketAddr,
    pub server_name: String,
    pub certificate: CertificateDer<'static>,
    pub hello: HelloRequest,
    /// None は Host の既定 Workspace を選ぶ。
    pub workspace_id: Option<WorkspaceId>,
    /// IdP に登録済みの loopback redirect URI。
    pub redirect_uri: String,
}

/// 検証済みの ID Token とアカウント。
pub struct DesktopOidcSession {
    pub id_token: Zeroizing<String>,
    pub subject: String,
    /// Host が認証時に選んだ Workspace。未指定接続ではこれを使う。
    pub workspace_id: Option<WorkspaceId>,
    /// Host の永続 ID。UI 表示と保存済み profile に使う。
    pub host_id: Option<String>,
}

/// OIDC ログインを実行し、Host が検証した ID Token と `sub` を返す。
pub fn login_desktop_oidc(request: DesktopOidcLogin) -> Result<DesktopOidcSession, Error> {
    let redirect_uri = parse_redirect_uri(&request.redirect_uri)?;
    let listener = bind_callback(&redirect_uri)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let required = read_auth_required(&runtime, &request)?;
    let oidc = required
        .oidc
        .ok_or("Host が OIDC ログインを提示していません")?;

    let discovery = discover(&oidc.issuer)?;
    let mut verifier_entropy = [0u8; 32];
    let mut state_entropy = [0u8; 16];
    getrandom::fill(&mut verifier_entropy)?;
    getrandom::fill(&mut state_entropy)?;
    let pkce = Pkce::from_entropy(&verifier_entropy, &state_entropy)
        .map_err(|_| "PKCE を生成できません")?;
    let scopes = oidc.scopes.iter().map(String::as_str).collect::<Vec<_>>();
    let url = authorization_url(
        &discovery.authorization_endpoint,
        &oidc.client_id,
        redirect_uri.as_str(),
        &scopes,
        &pkce,
    )
    .map_err(|_| "Authorization URL を生成できません")?;

    open_browser(&url)?;
    let code = wait_for_callback(listener, redirect_uri.path(), pkce.state(), LOGIN_TIMEOUT)?;
    let id_token = exchange(
        &discovery.token_endpoint,
        &oidc.client_id,
        &code,
        pkce.verifier(),
        redirect_uri.as_str(),
    )?;

    let config = crate::QuicConnectionConfig::oidc(
        request.address,
        request.server_name,
        request.certificate,
        request.hello,
        request.workspace_id,
        id_token.to_string(),
    );
    let hello = runtime.block_on(config.verify())?;
    let workspace_id = hello.workspace_id.clone();
    let host_id = hello.host_id.clone();
    let subject = hello.subject.ok_or("Host が OIDC subject を返しません")?;
    Ok(DesktopOidcSession {
        id_token,
        subject,
        workspace_id,
        host_id,
    })
}

fn read_auth_required(
    runtime: &tokio::runtime::Runtime,
    request: &DesktopOidcLogin,
) -> Result<AuthRequired, Error> {
    runtime.block_on(async {
        let mut client = crate::QuicClient::connect(
            request.address,
            &request.server_name,
            request.certificate.clone(),
            crate::RemoteLimits::default(),
        )
        .await?;
        client
            .send(&ClientMessage::Hello(request.hello.clone()))
            .await?;
        let message = tokio::time::timeout(AUTH_TIMEOUT, client.recv()).await??;
        match message {
            ServerMessage::AuthRequired(required) => Ok(required),
            _ => Err("Host が認証方式を返しません".into()),
        }
    })
}
