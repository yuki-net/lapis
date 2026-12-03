//! OIDC ID Token の検証。Host は Resource Server として JWKS の公開鍵だけを使う。

use std::{
    error::Error,
    fmt,
    io::Read,
    sync::{
        Arc, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use jsonwebtoken::{Algorithm, DecodingKey, Validation, decode, decode_header, jwk::JwkSet};
use serde::Deserialize;

const JWKS_REFRESH_INTERVAL: Duration = Duration::from_secs(300);
const JWKS_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_JWKS_BYTES: usize = 1024 * 1024;

/// Host が信頼する OIDC Provider の設定。
#[derive(Clone, Debug)]
pub struct OidcConfig {
    pub issuer: String,
    pub audience: String,
    pub allowed_algorithms: Vec<Algorithm>,
    pub clock_skew_seconds: u64,
}

impl OidcConfig {
    pub fn new(
        issuer: impl Into<String>,
        audience: impl Into<String>,
        allowed_algorithms: Vec<Algorithm>,
        clock_skew_seconds: u64,
    ) -> Result<Self, OidcError> {
        let config = Self {
            issuer: issuer.into(),
            audience: audience.into(),
            allowed_algorithms,
            clock_skew_seconds,
        };
        if config.issuer.is_empty() {
            return Err(OidcError::InvalidConfig("issuer is empty"));
        }
        if config.audience.is_empty() {
            return Err(OidcError::InvalidConfig("audience is empty"));
        }
        if config.allowed_algorithms.is_empty() {
            return Err(OidcError::InvalidConfig("allowed algorithms are empty"));
        }
        if config.allowed_algorithms.iter().any(|algorithm| {
            matches!(
                algorithm,
                Algorithm::HS256 | Algorithm::HS384 | Algorithm::HS512
            )
        }) {
            return Err(OidcError::InvalidConfig(
                "symmetric algorithms are not allowed",
            ));
        }
        Ok(config)
    }

    /// RS256 だけを許可する既定設定。Host の環境変数から組み立てる用途を想定する。
    pub fn new_rs256(
        issuer: impl Into<String>,
        audience: impl Into<String>,
        clock_skew_seconds: u64,
    ) -> Result<Self, OidcError> {
        Self::new(issuer, audience, vec![Algorithm::RS256], clock_skew_seconds)
    }
}

/// 検証済みの ID Token Claim。Host はこの値だけを Session の所有者判定に使う。
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OidcClaims {
    pub subject: String,
    pub issuer: String,
    pub audience: Vec<String>,
    pub expires_at: u64,
    pub client_id: Option<String>,
}

/// JWKS を保持し、ID Token を検証する。
#[derive(Debug)]
pub struct OidcVerifier {
    config: OidcConfig,
    keys: Arc<RwLock<JwkSet>>,
    jwks_uri: Option<String>,
    refresh_interval: Duration,
    shutdown: Arc<AtomicBool>,
}

impl OidcVerifier {
    pub fn new(config: OidcConfig, jwks: JwkSet) -> Result<Self, OidcError> {
        if jwks.keys.is_empty() {
            return Err(OidcError::InvalidConfig("JWKS is empty"));
        }
        Ok(Self {
            config,
            keys: Arc::new(RwLock::new(jwks)),
            jwks_uri: None,
            refresh_interval: JWKS_REFRESH_INTERVAL,
            shutdown: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn from_jwks_json(config: OidcConfig, jwks_json: &str) -> Result<Self, OidcError> {
        let jwks = serde_json::from_str(jwks_json).map_err(|_| OidcError::InvalidJwks)?;
        Self::new(config, jwks)
    }

    /// HTTPS の JWKS URI から初回取得する。失敗した場合は Host を起動しない。
    pub fn from_remote(config: OidcConfig, jwks_uri: impl Into<String>) -> Result<Self, OidcError> {
        Self::from_remote_inner(config, jwks_uri.into(), false)
    }

    #[cfg(test)]
    pub(crate) fn from_remote_http(
        config: OidcConfig,
        jwks_uri: impl Into<String>,
    ) -> Result<Self, OidcError> {
        Self::from_remote_inner(config, jwks_uri.into(), true)
    }

    fn from_remote_inner(
        config: OidcConfig,
        jwks_uri: String,
        allow_http: bool,
    ) -> Result<Self, OidcError> {
        if !allow_http && !jwks_uri.starts_with("https://") {
            return Err(OidcError::InsecureUri);
        }
        let jwks = fetch_jwks(&jwks_uri)?;
        Ok(Self {
            config,
            keys: Arc::new(RwLock::new(jwks)),
            jwks_uri: Some(jwks_uri),
            refresh_interval: JWKS_REFRESH_INTERVAL,
            shutdown: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn config(&self) -> &OidcConfig {
        &self.config
    }

    /// JWKS を再取得する。失敗時は既存の鍵を保持する。
    pub fn refresh(&self) -> Result<(), OidcError> {
        let Some(uri) = self.jwks_uri.as_ref() else {
            return Ok(());
        };
        let next = fetch_jwks(uri)?;
        *self.keys.write().map_err(|_| OidcError::InvalidJwks)? = next;
        Ok(())
    }

    /// 定期的に JWKS を更新する background thread を開始する。
    pub fn start_refresh(&self) -> Result<(), OidcError> {
        let Some(uri) = self.jwks_uri.clone() else {
            return Ok(());
        };
        let keys = self.keys.clone();
        let shutdown = self.shutdown.clone();
        let interval = self.refresh_interval;
        std::thread::Builder::new()
            .name("snowfairy-oidc-jwks".to_owned())
            .spawn(move || {
                while !shutdown.load(Ordering::Acquire) {
                    let mut waited = Duration::ZERO;
                    while waited < interval && !shutdown.load(Ordering::Acquire) {
                        std::thread::sleep(Duration::from_secs(1));
                        waited += Duration::from_secs(1);
                    }
                    if shutdown.load(Ordering::Acquire) {
                        break;
                    }
                    match fetch_jwks(&uri) {
                        Ok(next) => {
                            if let Ok(mut keys) = keys.write() {
                                *keys = next;
                            }
                        }
                        Err(error) => {
                            eprintln!("OIDC JWKS の更新に失敗しました: {error}");
                        }
                    }
                }
            })
            .map(|_| ())
            .map_err(|_| OidcError::RefreshUnavailable)
    }

    /// 署名・issuer・audience・exp・nbf を検証し、Session に使う Claim を返す。
    pub fn verify(&self, token: &str) -> Result<OidcClaims, OidcError> {
        match self.verify_once(token) {
            Err(OidcError::UnknownKey) if self.jwks_uri.is_some() => {
                self.refresh()?;
                self.verify_once(token)
            }
            result => result,
        }
    }

    fn verify_once(&self, token: &str) -> Result<OidcClaims, OidcError> {
        let header = decode_header(token).map_err(|_| OidcError::MalformedToken)?;
        if !self.config.allowed_algorithms.contains(&header.alg) {
            return Err(OidcError::UnsupportedAlgorithm);
        }
        let keys = self.keys.read().map_err(|_| OidcError::InvalidJwks)?;
        let key = self.decoding_key(header.kid.as_deref(), &keys)?;
        let mut validation = Validation::new(header.alg);
        validation.set_issuer(&[&self.config.issuer]);
        validation.set_audience(&[&self.config.audience]);
        validation.leeway = self.config.clock_skew_seconds;
        validation.set_required_spec_claims(&["exp", "iss", "aud", "sub"]);
        let data =
            decode::<Claims>(token, &key, &validation).map_err(|_| OidcError::InvalidClaims)?;
        let audience = match data.claims.aud {
            Audience::One(value) => vec![value],
            Audience::Many(values) => values,
        };
        Ok(OidcClaims {
            subject: data.claims.sub,
            issuer: data.claims.iss,
            audience,
            expires_at: data.claims.exp,
            client_id: data.claims.azp.or(data.claims.client_id),
        })
    }

    fn decoding_key(&self, kid: Option<&str>, keys: &JwkSet) -> Result<DecodingKey, OidcError> {
        let jwk = match kid {
            Some(kid) => keys.find(kid).ok_or(OidcError::UnknownKey)?,
            None if keys.keys.len() == 1 => &keys.keys[0],
            None => return Err(OidcError::UnknownKey),
        };
        DecodingKey::from_jwk(jwk).map_err(|_| OidcError::InvalidKey)
    }
}

impl Drop for OidcVerifier {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
    }
}

fn fetch_jwks(uri: &str) -> Result<JwkSet, OidcError> {
    let redirects = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.url().scheme() != "https" {
            attempt.error("HTTPS redirect required")
        } else {
            attempt.follow()
        }
    });
    let client = reqwest::blocking::Client::builder()
        .timeout(JWKS_TIMEOUT)
        .redirect(redirects)
        .build()
        .map_err(|_| OidcError::RemoteUnavailable)?;
    let response = client
        .get(uri)
        .send()
        .map_err(|_| OidcError::RemoteUnavailable)?;
    if !response.status().is_success() {
        return Err(OidcError::RemoteUnavailable);
    }
    let mut body = Vec::new();
    response
        .take((MAX_JWKS_BYTES + 1) as u64)
        .read_to_end(&mut body)
        .map_err(|_| OidcError::RemoteUnavailable)?;
    if body.len() > MAX_JWKS_BYTES {
        return Err(OidcError::JwksTooLarge);
    }
    serde_json::from_slice(&body).map_err(|_| OidcError::InvalidJwks)
}

#[derive(Debug)]
pub enum OidcError {
    InvalidConfig(&'static str),
    InvalidJwks,
    InvalidKey,
    UnknownKey,
    MalformedToken,
    UnsupportedAlgorithm,
    InvalidClaims,
    RemoteUnavailable,
    InsecureUri,
    JwksTooLarge,
    RefreshUnavailable,
}

impl fmt::Display for OidcError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::InvalidConfig(reason) => reason,
            Self::InvalidJwks => "JWKS is invalid",
            Self::InvalidKey => "JWK is not a usable verification key",
            Self::UnknownKey => "token key is not trusted",
            Self::MalformedToken => "token header is invalid",
            Self::UnsupportedAlgorithm => "token algorithm is not allowed",
            Self::InvalidClaims => "token claims are invalid",
            Self::RemoteUnavailable => "JWKS is unavailable",
            Self::InsecureUri => "JWKS URI must use HTTPS",
            Self::JwksTooLarge => "JWKS response is too large",
            Self::RefreshUnavailable => "JWKS refresh thread is unavailable",
        })
    }
}

impl Error for OidcError {}

#[cfg(test)]
pub(crate) use tests::{TEST_JWKS, test_token, test_token_for, test_verifier};

#[derive(Deserialize)]
struct Claims {
    sub: String,
    iss: String,
    aud: Audience,
    exp: u64,
    #[serde(default)]
    azp: Option<String>,
    #[serde(default)]
    client_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Audience {
    One(String),
    Many(Vec<String>),
}

#[cfg(test)]
mod tests;
