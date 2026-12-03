//! Web 向け OIDC Authorization Code + PKCE の開始と callback。

use std::{env::VarError, error::Error, fmt, time::Duration};

const DEFAULT_SCOPES: &str = "openid profile";
const DEFAULT_PENDING_TTL: Duration = Duration::from_secs(300);
const MAX_PENDING: usize = 256;
const EXCHANGE_TIMEOUT: Duration = Duration::from_secs(30);
const MAX_TOKEN_RESPONSE: usize = 1024 * 1024;

/// Web bridge が IdP へリダイレクトするための設定。
#[derive(Clone, PartialEq, Eq)]
pub struct WebOidcConfig {
    pub authorization_endpoint: String,
    pub token_endpoint: String,
    pub client_id: String,
    pub client_secret: Option<String>,
    pub redirect_uri: String,
    pub scopes: Vec<String>,
}

impl fmt::Debug for WebOidcConfig {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("WebOidcConfig")
            .field("authorization_endpoint", &self.authorization_endpoint)
            .field("token_endpoint", &self.token_endpoint)
            .field("client_id", &self.client_id)
            .field(
                "client_secret",
                &self.client_secret.as_ref().map(|_| "[redacted]"),
            )
            .field("redirect_uri", &self.redirect_uri)
            .field("scopes", &self.scopes)
            .finish()
    }
}

impl WebOidcConfig {
    pub fn from_env() -> Result<Option<Self>, WebOidcError> {
        Self::from_lookup(|name| match std::env::var(name) {
            Ok(value) => Ok(Some(value)),
            Err(VarError::NotPresent) => Ok(None),
            Err(VarError::NotUnicode(_)) => Err(WebOidcError::InvalidEnv(name.to_owned())),
        })
    }

    #[cfg(test)]
    fn from_values(lookup: impl Fn(&str) -> Option<String>) -> Result<Option<Self>, WebOidcError> {
        Self::from_lookup(|name| Ok(lookup(name)))
    }

    fn from_lookup(
        lookup: impl Fn(&str) -> Result<Option<String>, WebOidcError>,
    ) -> Result<Option<Self>, WebOidcError> {
        let authorization_endpoint = lookup("SNOWFAIRY_WEB_OIDC_AUTHORIZATION_ENDPOINT")?;
        let token_endpoint = lookup("SNOWFAIRY_WEB_OIDC_TOKEN_ENDPOINT")?;
        let client_id = lookup("SNOWFAIRY_WEB_OIDC_CLIENT_ID")?;
        let client_secret = lookup("SNOWFAIRY_WEB_OIDC_CLIENT_SECRET")?;
        let redirect_uri = lookup("SNOWFAIRY_WEB_OIDC_REDIRECT_URI")?;
        if authorization_endpoint.is_none()
            && token_endpoint.is_none()
            && client_id.is_none()
            && client_secret.is_none()
            && redirect_uri.is_none()
        {
            return Ok(None);
        }
        let authorization_endpoint =
            authorization_endpoint.ok_or(WebOidcError::Missing("authorization endpoint"))?;
        let token_endpoint = token_endpoint.ok_or(WebOidcError::Missing("token endpoint"))?;
        let client_id = client_id.ok_or(WebOidcError::Missing("client id"))?;
        let redirect_uri = redirect_uri.ok_or(WebOidcError::Missing("redirect uri"))?;
        if client_id.trim().is_empty() {
            return Err(WebOidcError::Missing("client id"));
        }
        if client_secret.as_deref() == Some("") {
            return Err(WebOidcError::Missing("client secret"));
        }
        validate_https_url("authorization endpoint", &authorization_endpoint)?;
        validate_https_url("token endpoint", &token_endpoint)?;
        validate_https_url("redirect uri", &redirect_uri)?;
        let scopes = lookup("SNOWFAIRY_WEB_OIDC_SCOPES")?
            .unwrap_or_else(|| DEFAULT_SCOPES.to_owned())
            .split_whitespace()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        if scopes.is_empty() {
            return Err(WebOidcError::Missing("scopes"));
        }
        Ok(Some(Self {
            authorization_endpoint,
            token_endpoint,
            client_id,
            client_secret,
            redirect_uri,
            scopes,
        }))
    }
}

fn validate_https_url(name: &'static str, value: &str) -> Result<(), WebOidcError> {
    if value.chars().any(char::is_control) {
        return Err(WebOidcError::InvalidUrl(name));
    }
    let url = url::Url::parse(value).map_err(|_| WebOidcError::InvalidUrl(name))?;
    if url.scheme() != "https" {
        return Err(WebOidcError::InsecureEndpoint);
    }
    if url.host_str().is_none() {
        return Err(WebOidcError::InvalidUrl(name));
    }
    if url.fragment().is_some() {
        return Err(WebOidcError::FragmentNotAllowed(name));
    }
    Ok(())
}

#[derive(Debug)]
pub enum WebOidcError {
    Missing(&'static str),
    InsecureEndpoint,
    InvalidEnv(String),
    InvalidUrl(&'static str),
    FragmentNotAllowed(&'static str),
    Random,
    Pkce,
    State,
    TooManyPending,
    UnknownState,
    ExpiredState,
    HttpClient,
    TokenRequest,
    TokenStatus(u16),
    TokenResponse,
    TokenResponseTooLarge,
    TokenRejected,
    MissingIdToken,
}

impl fmt::Display for WebOidcError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(field) => write!(formatter, "OIDC {field} is not configured"),
            Self::InsecureEndpoint => formatter.write_str("OIDC endpoints must use HTTPS"),
            Self::InvalidEnv(name) => {
                write!(formatter, "OIDC environment variable {name} is invalid")
            }
            Self::InvalidUrl(field) => write!(formatter, "OIDC {field} is not a valid URL"),
            Self::FragmentNotAllowed(field) => {
                write!(formatter, "OIDC {field} must not contain a fragment")
            }
            Self::Random => formatter.write_str("OIDC random generation failed"),
            Self::Pkce => formatter.write_str("OIDC PKCE generation failed"),
            Self::State => formatter.write_str("OIDC state is unavailable"),
            Self::TooManyPending => formatter.write_str("OIDC pending login limit reached"),
            Self::UnknownState => formatter.write_str("OIDC callback state is unknown"),
            Self::ExpiredState => formatter.write_str("OIDC callback state has expired"),
            Self::HttpClient => formatter.write_str("OIDC HTTP client is unavailable"),
            Self::TokenRequest => formatter.write_str("OIDC token request failed"),
            Self::TokenStatus(status) => write!(formatter, "OIDC token endpoint returned {status}"),
            Self::TokenResponse => formatter.write_str("OIDC token response is invalid"),
            Self::TokenResponseTooLarge => {
                formatter.write_str("OIDC token response exceeds the size limit")
            }
            Self::TokenRejected => formatter.write_str("OIDC token endpoint rejected the code"),
            Self::MissingIdToken => formatter.write_str("OIDC token response has no ID token"),
        }
    }
}

impl Error for WebOidcError {}

mod broker;
mod routes;
#[cfg(test)]
mod tests;

pub use broker::{OidcBroker, from_env};
pub use routes::{callback, start};
