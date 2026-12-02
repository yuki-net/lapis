//! 認可コードと ID Token の交換、ブラウザーの起動。

use std::{io::Read, process::Command};

use serde::Deserialize;
use zeroize::Zeroizing;

use super::{EXCHANGE_TIMEOUT, Error, MAX_TOKEN_RESPONSE};

#[derive(Deserialize)]
struct TokenResponse {
    id_token: Option<String>,
    error: Option<String>,
}

pub(super) fn exchange(
    token_endpoint: &str,
    client_id: &str,
    code: &str,
    verifier: &str,
    redirect_uri: &str,
) -> Result<Zeroizing<String>, Error> {
    let client = reqwest::blocking::Client::builder()
        .timeout(EXCHANGE_TIMEOUT)
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    let form = [
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", redirect_uri),
        ("client_id", client_id),
        ("code_verifier", verifier),
    ];
    let response = client.post(token_endpoint).form(&form).send()?;
    if !response.status().is_success() {
        return Err(format!("OIDC token endpoint が {} を返しました", response.status()).into());
    }
    let mut body = Vec::new();
    response
        .take(MAX_TOKEN_RESPONSE as u64 + 1)
        .read_to_end(&mut body)?;
    if body.len() > MAX_TOKEN_RESPONSE {
        return Err("OIDC token 応答が大きすぎます".into());
    }
    let token: TokenResponse = serde_json::from_slice(&body)?;
    if token.error.is_some() {
        return Err("OIDC token endpoint が code を拒否しました".into());
    }
    let id_token = token
        .id_token
        .filter(|value| !value.is_empty())
        .ok_or("OIDC token 応答に ID Token がありません")?;
    Ok(Zeroizing::new(id_token))
}

pub(super) fn open_browser(url: &str) -> Result<(), Error> {
    #[cfg(target_os = "windows")]
    let status = Command::new("rundll32.exe")
        .args(["url.dll,FileProtocolHandler", url])
        .status()?;
    #[cfg(target_os = "macos")]
    let status = Command::new("open").arg(url).status()?;
    #[cfg(all(unix, not(target_os = "macos")))]
    let status = Command::new("xdg-open").arg(url).status()?;
    if !status.success() {
        return Err("ブラウザーを開けませんでした".into());
    }
    Ok(())
}
