use std::fmt;

use protocol_wire::CredentialId;
use zeroize::Zeroize;

/// Host が発行する credential の secret 長。wire の認証要求と同じ固定長。
pub const SECRET_BYTES: usize = 32;

/// Client が保持する credential。secret は Debug に含めない。
pub struct CredentialHandle {
    id: CredentialId,
    secret: [u8; SECRET_BYTES],
}

impl CredentialHandle {
    pub fn new(id: CredentialId, secret: [u8; SECRET_BYTES]) -> Self {
        Self { id, secret }
    }

    /// 認証 message を検証済みの固定長 byte 列へ decode した生成口。
    pub fn from_parts(id: CredentialId, secret: &mut [u8; SECRET_BYTES]) -> Self {
        Self::new(id, std::mem::take(secret))
    }

    pub fn id(&self) -> &CredentialId {
        &self.id
    }

    pub fn secret_bytes(&self) -> &[u8; SECRET_BYTES] {
        &self.secret
    }
}

impl Drop for CredentialHandle {
    fn drop(&mut self) {
        self.secret.zeroize();
    }
}

impl fmt::Debug for CredentialHandle {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("CredentialHandle")
            .field("id", &self.id)
            .field("secret", &"REDACTED")
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_handle_takes_and_clears_the_transport_buffer() {
        let id = CredentialId::parse("0123456789abcdef0123456789abcdef").unwrap();
        let mut secret = [7; SECRET_BYTES];
        let credential = CredentialHandle::from_parts(id, &mut secret);

        assert_eq!(secret, [0; SECRET_BYTES]);
        assert_eq!(credential.secret_bytes(), &[7; SECRET_BYTES]);
    }
}
