//! OIDC discovery と IdP endpoint の検証。

use std::io::Read;

use serde::Deserialize;

use super::{AUTH_TIMEOUT, Error, MAX_DISCOVERY};

#[derive(Deserialize)]
pub(super) struct Discovery {
    pub(super) authorization_endpoint: String,
    pub(super) token_endpoint: String,
}

pub(super) fn discover(issuer: &str) -> Result<Discovery, Error> {
    discover_inner(issuer, false)
}

#[cfg(test)]
pub(super) fn discover_http(issuer: &str) -> Result<Discovery, Error> {
    discover_inner(issuer, true)
}

fn discover_inner(issuer: &str, allow_http: bool) -> Result<Discovery, Error> {
    let issuer = issuer.trim_end_matches('/');
    let url = format!("{issuer}/.well-known/openid-configuration");
    let client = reqwest::blocking::Client::builder()
        .timeout(AUTH_TIMEOUT)
        .redirect(https_redirects())
        .build()?;
    let response = client.get(&url).send()?;
    if !response.status().is_success() {
        return Err("OIDC discovery が失敗しました".into());
    }
    let mut body = Vec::new();
    response
        .take(MAX_DISCOVERY as u64 + 1)
        .read_to_end(&mut body)?;
    if body.len() > MAX_DISCOVERY {
        return Err("OIDC discovery の応答が大きすぎます".into());
    }
    let discovery: Discovery = serde_json::from_slice(&body)?;
    validate_endpoint(
        "authorization_endpoint",
        &discovery.authorization_endpoint,
        allow_http,
    )?;
    validate_endpoint("token_endpoint", &discovery.token_endpoint, allow_http)?;
    Ok(discovery)
}

fn https_redirects() -> reqwest::redirect::Policy {
    reqwest::redirect::Policy::custom(|attempt| {
        if attempt.url().scheme() != "https" {
            attempt.error("HTTPS redirect required")
        } else {
            attempt.follow()
        }
    })
}

pub(super) fn validate_endpoint(
    name: &'static str,
    value: &str,
    allow_http: bool,
) -> Result<(), Error> {
    if value.chars().any(char::is_control) {
        return Err(format!("OIDC {name} が不正です").into());
    }
    let url = reqwest::Url::parse(value)?;
    let scheme_allowed = url.scheme() == "https" || (allow_http && url.scheme() == "http");
    if !scheme_allowed || url.host_str().is_none() || url.fragment().is_some() {
        return Err(format!("OIDC {name} は HTTPS URL で指定してください").into());
    }
    Ok(())
}
