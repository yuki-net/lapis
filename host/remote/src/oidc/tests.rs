use super::*;
use jsonwebtoken::{EncodingKey, Header, encode, get_current_timestamp};
use serde_json::json;

const TEST_PEM: &str = r#"-----BEGIN PRIVATE KEY-----
MIIEvAIBADANBgkqhkiG9w0BAQEFAASCBKYwggSiAgEAAoIBAQC75fnniddTEX6z
yKfXLoMROp6pYDTACkXExf9Xy5EkSRc4Lc9k2eGYAcEXISw0v7IoXiG400C3WBrj
Bztvki9qacq0SrCSCqGk+vMJ8wZpNPsSK4y1ruZgXQCQ61NjbXv0gsoVIMLAUL0+
XGnavTizTK7E8YPF06W34Jt1rqHBNPW9wwM1CpWKmfd5F0rflGLu3bVTvzB6kxzQ
8cDU9XjQBz9TDroLzMrmNxGikhsoX0PVZv30RsbgEsSDiLW5GOIfsKh00P6IHZI1
ysFRsrh/4trFVq4rPGC2CV9AgTX897QeBWkdduv/IMfJCCV6R1QlwEcKVYqq6kXA
Ir6yrM9jAgMBAAECggEAST+/muwo9XiqAJM2HxRCQxqrlJLtLXoztaCMSOESXWdi
9mMhaQrpP5VbfVVQwuWCIeuEUOWF4pOls6BzoqyF8IF6ZKuDRwN+/W5ZBaVod+YQ
BIbWrVMX+zP2Twh2MxoQywKbnf3t/gPbqm5jU8MVUgyQSzVtrday0UptwERKSaNb
aIjKj2XDOQu6FOT2BNfiJwbiCxLTSrOWW4/aSi4H9NN3xDnhRAzsk3Q0tp3uPjwN
FdMUPY1XdixdNqRjKY+Ll0+XWKzukMhLQtjCvalx4yVwQpOlkbmTBc0BMjQeJIxr
U5K25MGPoTl74HDV/zGxp2CP6FGgWicS1ZL4Bgf8ZQKBgQD9dA0QPU8w2eu81dD+
eY1VVkEq+TiKUfgDFKfFkdyCOXekiQ+fM1S3/cxHv+8z6+DZ1NVYsbvJBV2gf6eg
q2zpw5Ltb73HCfi+ncgrB2+jGYLzw0ZsaUqpUSYpV5RjPs7MQ6TzpivRof2cx1Xe
tIJBAVDJqf+cSOs8ZPdaCgI6nwKBgQC9yUzoJig8b6Pm6cQXpPXLHkj4vHG7u1PF
fVH5W6I3zkYXQKOCvDr28+63o+8K926S8iIcSwd4zng+iyATb4gTkOU+zqmumvAs
2NC0snCUYmscYVnjdtTn7EeWaXNUkTvZnAVcZVZzs1/t4SD1sbKRrmF/rqC5lXNT
W8hfflN4vQKBgG83e3wCyzsuhSlJ0fm4sPIfdV08GzlnGqOPbsddaBukyAFlO3uq
dKSANCHP8VEhUnuDz1KqOzLMrfb9zTrNvm8dqN2TyP0MPSC379wh2TUCvtnkeISd
92sw9sPxcGXUa75qeHmKE3Rb1wPy3JVrNDT+NMspU8bqoH7R91CFT9EVAoGAVlWd
g7nf8eZDZEcRakQjgDwNrAFlp6YG7L8erFXQDJzsa6V+/HkORcsf3DBaDN4UUgqO
E9rZ0k3yi1kUxWKmP2hZsOGodQKMoYocHydRaV8AJM/waTZkkgB9bGIaEe1jkZGV
Krv6wPVnfTo9mSc1+WmfdssE2IexB8mn9DDuXe0CgYBPwQsVwtC0bixAZmVv83V+
n6MTTfmQLH8PsvFGsAZ16xBIKfEzzheE0lFQFod00k1OzUj+IYJRmp671qPpcTT7
t0f+7q2VROR7iJ6VMePTAuTKUgXM5Q6lmHm3ocrbft7gI9egFt/giCtC7VgFHTdo
QpNdCy1VwA1iKz1CyJaSeQ==
-----END PRIVATE KEY-----"#;

pub(crate) const TEST_JWKS: &str = r#"{"keys":[{"kty":"RSA","kid":"test-key","use":"sig","alg":"RS256","n":"u-X554nXUxF-s8in1y6DETqeqWA0wApFxMX_V8uRJEkXOC3PZNnhmAHBFyEsNL-yKF4huNNAt1ga4wc7b5IvamnKtEqwkgqhpPrzCfMGaTT7EiuMta7mYF0AkOtTY2179ILKFSDCwFC9Plxp2r04s0yuxPGDxdOlt-Cbda6hwTT1vcMDNQqVipn3eRdK35Ri7t21U78wepMc0PHA1PV40Ac_Uw66C8zK5jcRopIbKF9D1Wb99EbG4BLEg4i1uRjiH7CodND-iB2SNcrBUbK4f-LaxVauKzxgtglfQIE1_Pe0HgVpHXbr_yDHyQglekdUJcBHClWKqupFwCK-sqzPYw","e":"AQAB"}]}"#;

fn config() -> OidcConfig {
    OidcConfig::new(
        "https://idp.example",
        "snowfairy",
        vec![Algorithm::RS256],
        60,
    )
    .unwrap()
}

fn verifier() -> OidcVerifier {
    OidcVerifier::from_jwks_json(config(), TEST_JWKS).unwrap()
}

pub(crate) fn test_verifier() -> OidcVerifier {
    verifier()
}

pub(crate) fn test_token(subject: &str, expires_at: u64) -> String {
    test_token_for("https://idp.example", subject, expires_at)
}

pub(crate) fn test_token_for(issuer: &str, subject: &str, expires_at: u64) -> String {
    let claims = json!({
        "sub": subject,
        "iss": issuer,
        "aud": "snowfairy",
        "exp": expires_at,
    });
    token(claims)
}

fn token(claims: serde_json::Value) -> String {
    let header = Header {
        alg: Algorithm::RS256,
        kid: Some("test-key".to_owned()),
        ..Default::default()
    };
    let key = EncodingKey::from_rsa_pem(TEST_PEM.as_bytes()).unwrap();
    encode(&header, &claims, &key).unwrap()
}

#[test]
fn remote_jwks_is_fetched() {
    use std::{
        io::{Read, Write},
        net::TcpListener,
    };

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0u8; 1024];
        let _ = stream.read(&mut request);
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
            TEST_JWKS.len(),
            TEST_JWKS
        );
        stream.write_all(response.as_bytes()).unwrap();
    });
    let verifier =
        OidcVerifier::from_remote_http(config(), format!("http://{address}/jwks")).unwrap();
    server.join().unwrap();

    let now = get_current_timestamp();
    let claims = json!({
        "sub": "alice",
        "iss": "https://idp.example",
        "aud": "snowfairy",
        "exp": now + 300,
    });
    assert!(verifier.verify(&token(claims)).is_ok());
}

#[test]
fn valid_token_returns_claims() {
    let now = get_current_timestamp();
    let claims = json!({
        "sub": "alice",
        "iss": "https://idp.example",
        "aud": "snowfairy",
        "exp": now + 300,
        "nbf": now - 1,
        "azp": "snowfairy-web",
    });
    let verified = verifier().verify(&token(claims)).unwrap();
    assert_eq!(verified.subject, "alice");
    assert_eq!(verified.audience, vec!["snowfairy".to_owned()]);
    assert_eq!(verified.client_id.as_deref(), Some("snowfairy-web"));
}

#[test]
fn wrong_issuer_is_rejected() {
    let now = get_current_timestamp();
    let claims = json!({
        "sub": "alice",
        "iss": "https://other.example",
        "aud": "snowfairy",
        "exp": now + 300,
    });
    assert!(verifier().verify(&token(claims)).is_err());
}

#[test]
fn wrong_audience_is_rejected() {
    let now = get_current_timestamp();
    let claims = json!({
        "sub": "alice",
        "iss": "https://idp.example",
        "aud": "other",
        "exp": now + 300,
    });
    assert!(verifier().verify(&token(claims)).is_err());
}

#[test]
fn expired_token_is_rejected() {
    let now = get_current_timestamp();
    let claims = json!({
        "sub": "alice",
        "iss": "https://idp.example",
        "aud": "snowfairy",
        "exp": now - 120,
    });
    assert!(verifier().verify(&token(claims)).is_err());
}

#[test]
fn unknown_key_is_rejected() {
    let now = get_current_timestamp();
    let claims = json!({
        "sub": "alice",
        "iss": "https://idp.example",
        "aud": "snowfairy",
        "exp": now + 300,
    });
    let header = Header {
        alg: Algorithm::RS256,
        kid: Some("unknown".to_owned()),
        ..Default::default()
    };
    let key = EncodingKey::from_rsa_pem(TEST_PEM.as_bytes()).unwrap();
    let token = encode(&header, &claims, &key).unwrap();
    assert!(verifier().verify(&token).is_err());
}

#[test]
fn symmetric_algorithm_is_rejected() {
    let now = get_current_timestamp();
    let claims = json!({
        "sub": "alice",
        "iss": "https://idp.example",
        "aud": "snowfairy",
        "exp": now + 300,
    });
    let header = Header::new(Algorithm::HS256);
    let token = encode(&header, &claims, &EncodingKey::from_secret(b"secret")).unwrap();
    assert!(verifier().verify(&token).is_err());
}
