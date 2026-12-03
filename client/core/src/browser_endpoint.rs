//! ブラウザーが WebTransport の接続先と証明書ハッシュを保持する。
//!
//! 接続先はページの invite fragment から組み立てる。ページサーバーへ問い合わせない。
//! 型の正本は `wire` に置き、ここではブラウザー向けの検証だけを提供する。

pub use protocol_wire::WebTransportEndpoint;

/// URL とハッシュの形を検証する。認証はここでは行わない。
pub fn validate(endpoint: &WebTransportEndpoint) -> Result<(), String> {
    let url = endpoint
        .url
        .parse::<url::Url>()
        .map_err(|_| "接続先のURLが不正です".to_owned())?;
    if url.scheme() != "https" {
        return Err("接続先は https である必要があります".into());
    }
    if url.host_str().is_none() {
        return Err("接続先のホストがありません".into());
    }
    if endpoint.certificate_sha256.len() != 32 {
        return Err("証明書ハッシュの長さが不正です".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn endpoint_requires_https_and_a_sha256_digest() {
        let valid = WebTransportEndpoint {
            url: "https://127.0.0.1:4787/snowfairy".into(),
            certificate_sha256: vec![0; 32],
        };
        assert!(validate(&valid).is_ok());

        let insecure = WebTransportEndpoint {
            url: "http://127.0.0.1:4787/snowfairy".into(),
            certificate_sha256: vec![0; 32],
        };
        assert!(validate(&insecure).is_err());

        let short = WebTransportEndpoint {
            url: "https://127.0.0.1:4787/snowfairy".into(),
            certificate_sha256: vec![0; 31],
        };
        assert!(validate(&short).is_err());
    }
}
