use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, Instant},
};

use client_core::pkce::{Pkce, authorization_url};
use serde::Deserialize;

use super::{
    DEFAULT_PENDING_TTL, EXCHANGE_TIMEOUT, MAX_PENDING, MAX_TOKEN_RESPONSE, WebOidcConfig,
    WebOidcError,
};

/// 進行中の Authorization Code を state で管理する。
pub struct OidcBroker {
    config: WebOidcConfig,
    pending_ttl: Duration,
    pub(super) pending: Mutex<HashMap<String, Pending>>,
}

pub(super) struct Pending {
    /// callback の token 交換で使う。
    pub(super) verifier: String,
    pub(super) expires_at: Instant,
}

/// 環境変数から `OidcBroker` を作る。未設定なら `None`。
pub fn from_env() -> Result<Option<OidcBroker>, WebOidcError> {
    let Some(config) = WebOidcConfig::from_env()? else {
        return Ok(None);
    };
    Ok(Some(OidcBroker::new(config)))
}

impl OidcBroker {
    pub fn new(config: WebOidcConfig) -> Self {
        Self {
            config,
            pending_ttl: DEFAULT_PENDING_TTL,
            pending: Mutex::new(HashMap::new()),
        }
    }

    /// PKCE の verifier / state を作り、Authorization Endpoint の URL を返す。
    pub fn start(&self) -> Result<String, WebOidcError> {
        let mut verifier_entropy = [0u8; 32];
        let mut state_entropy = [0u8; 16];
        getrandom::fill(&mut verifier_entropy).map_err(|_| WebOidcError::Random)?;
        getrandom::fill(&mut state_entropy).map_err(|_| WebOidcError::Random)?;
        let pkce = Pkce::from_entropy(&verifier_entropy, &state_entropy)
            .map_err(|_| WebOidcError::Pkce)?;
        let mut pending = self.pending.lock().map_err(|_| WebOidcError::State)?;
        let now = Instant::now();
        pending.retain(|_, value| value.expires_at > now);
        if pending.len() >= MAX_PENDING {
            return Err(WebOidcError::TooManyPending);
        }
        let url = authorization_url(
            &self.config.authorization_endpoint,
            &self.config.client_id,
            &self.config.redirect_uri,
            &self
                .config
                .scopes
                .iter()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            &pkce,
        )
        .map_err(|_| WebOidcError::Pkce)?;
        pending.insert(
            pkce.state().to_owned(),
            Pending {
                verifier: pkce.verifier().to_owned(),
                expires_at: now + self.pending_ttl,
            },
        );
        Ok(url)
    }

    /// state を一度だけ消費し、対応する PKCE verifier を返す。
    pub(super) fn take_pending(&self, state: &str) -> Result<String, WebOidcError> {
        let mut pending = self.pending.lock().map_err(|_| WebOidcError::State)?;
        let value = pending.remove(state).ok_or(WebOidcError::UnknownState)?;
        if value.expires_at <= Instant::now() {
            return Err(WebOidcError::ExpiredState);
        }
        Ok(value.verifier)
    }

    /// Authorization Code を token endpoint で ID Token と交換する。
    pub(super) async fn exchange(
        &self,
        code: &str,
        verifier: &str,
    ) -> Result<String, WebOidcError> {
        let client = reqwest::Client::builder()
            .timeout(EXCHANGE_TIMEOUT)
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| WebOidcError::HttpClient)?;
        let form = [
            ("grant_type", "authorization_code"),
            ("code", code),
            ("redirect_uri", self.config.redirect_uri.as_str()),
            ("client_id", self.config.client_id.as_str()),
            ("code_verifier", verifier),
        ];
        let mut request = client.post(&self.config.token_endpoint).form(&form);
        if let Some(secret) = self.config.client_secret.as_deref() {
            request = request.basic_auth(&self.config.client_id, Some(secret));
        }
        let mut response = request
            .send()
            .await
            .map_err(|_| WebOidcError::TokenRequest)?;
        if !response.status().is_success() {
            return Err(WebOidcError::TokenStatus(response.status().as_u16()));
        }
        let body = read_limited(&mut response).await?;
        let token: TokenResponse =
            serde_json::from_slice(&body).map_err(|_| WebOidcError::TokenResponse)?;
        if token.error.is_some() {
            return Err(WebOidcError::TokenRejected);
        }
        token
            .id_token
            .filter(|value| !value.is_empty())
            .ok_or(WebOidcError::MissingIdToken)
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    id_token: Option<String>,
    error: Option<String>,
}

/// 応答本文を上限付きで読み切る。
async fn read_limited(response: &mut reqwest::Response) -> Result<Vec<u8>, WebOidcError> {
    if response
        .content_length()
        .is_some_and(|length| length > MAX_TOKEN_RESPONSE as u64)
    {
        return Err(WebOidcError::TokenResponseTooLarge);
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| WebOidcError::TokenRequest)?
    {
        if body.len() + chunk.len() > MAX_TOKEN_RESPONSE {
            return Err(WebOidcError::TokenResponseTooLarge);
        }
        body.extend_from_slice(&chunk);
    }
    Ok(body)
}
