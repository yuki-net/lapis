use super::*;

impl<C: Clock, R: RandomSource> RemoteAuth<C, R> {
    pub fn revoke(&mut self, credential_id: &CredentialId) -> bool {
        let removed = self.credentials.remove(credential_id).is_some();
        if removed {
            self.sessions.retain(
                |_, owner| !matches!(owner, SessionOwner::Credential(id) if id == credential_id),
            );
        }
        removed
    }

    pub fn disconnect(&mut self, session_id: &SessionId) -> bool {
        self.sessions.remove(session_id).is_some()
    }

    pub fn authorize_request(
        &self,
        grant: &SessionGrant,
        request: &RequestBody,
    ) -> Result<(), AccessError> {
        self.require_active_session(grant)
            .map_err(AccessError::Authentication)?;
        if let Some(workspace_id) = request.workspace_id() {
            // Workspace へ接続する要求だけは、`workspace.switch` を持つ Session に
            // 限り別 Workspace を許す。切替後の権限確認はセッション側で行う。
            let switching = matches!(request, RequestBody::WorkspaceConnect(_))
                && grant.require_workspace_switch().is_ok();
            if !switching {
                grant
                    .require_workspace(workspace_id)
                    .map_err(AccessError::Authorization)?;
            }
        }
        grant
            .require_request(request)
            .map_err(AccessError::Authorization)
    }

    pub(super) fn require_enabled(&self) -> Result<(), AuthError> {
        if self.enabled {
            Ok(())
        } else {
            Err(AuthError::Disabled)
        }
    }

    pub(super) fn expiry(&self, lifetime: u64) -> u64 {
        self.clock.now_unix_seconds().saturating_add(lifetime)
    }

    pub(crate) fn require_active_session(&self, grant: &SessionGrant) -> Result<(), AuthError> {
        self.require_enabled()?;
        let owner = self
            .sessions
            .get(grant.session_id())
            .ok_or(AuthError::CredentialUnavailable)?;
        let SessionOwner::Credential(credential_id) = owner;
        let record = self
            .credentials
            .get(credential_id)
            .ok_or(AuthError::CredentialUnavailable)?;
        if self.clock.now_unix_seconds() >= record.expires_at {
            return Err(AuthError::CredentialExpired);
        }
        Ok(())
    }

    pub(super) fn purge_expired_credentials(&mut self) {
        let now = self.clock.now_unix_seconds();
        self.credentials
            .retain(|_, credential| credential.expires_at > now);
        self.sessions.retain(|_, owner| {
            let SessionOwner::Credential(credential_id) = owner;
            self.credentials.contains_key(credential_id)
        });
    }

    pub(super) fn generate_session_id(&mut self) -> Result<SessionId, AuthError> {
        let id = crate::credential::generate_id(&mut self.random).map_err(AuthError::Random)?;
        SessionId::try_new(format!("session-{}", id.as_str()))
            .map_err(|_| AuthError::CredentialUnavailable)
    }

    pub(super) fn generate_credential_id(&mut self) -> Result<CredentialId, AuthError> {
        for _ in 0..4 {
            let id = crate::credential::generate_id(&mut self.random).map_err(AuthError::Random)?;
            if !self.credentials.contains_key(&id) {
                return Ok(id);
            }
        }
        Err(AuthError::Random(RandomError))
    }
}
