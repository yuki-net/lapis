use super::*;

impl<C: Clock, R: RandomSource> RemoteAuth<C, R> {
    pub fn authenticate(
        &mut self,
        credential: &CredentialHandle,
        client_id: &ClientId,
        workspace_id: &WorkspaceId,
    ) -> Result<SessionGrant, AuthError> {
        self.authenticate_inner(credential, client_id, Some(workspace_id), None)
    }

    /// credential が発行された Host を Client が表明する場合の認証。
    pub fn authenticate_with_host(
        &mut self,
        credential: &CredentialHandle,
        client_id: &ClientId,
        workspace_id: &WorkspaceId,
        host_id: Option<&str>,
    ) -> Result<SessionGrant, AuthError> {
        self.authenticate_inner(credential, client_id, Some(workspace_id), host_id)
    }

    /// Workspace を指定せず、固定先または Host の primary Workspace で Session を発行する。
    pub fn authenticate_auto(
        &mut self,
        credential: &CredentialHandle,
        client_id: &ClientId,
    ) -> Result<SessionGrant, AuthError> {
        self.authenticate_inner(credential, client_id, None, None)
    }

    /// Host を表明し、Workspace を指定せずに認証する。
    pub fn authenticate_auto_with_host(
        &mut self,
        credential: &CredentialHandle,
        client_id: &ClientId,
        host_id: Option<&str>,
    ) -> Result<SessionGrant, AuthError> {
        self.authenticate_inner(credential, client_id, None, host_id)
    }

    pub(super) fn authenticate_inner(
        &mut self,
        credential: &CredentialHandle,
        client_id: &ClientId,
        workspace_id: Option<&WorkspaceId>,
        expected_host_id: Option<&str>,
    ) -> Result<SessionGrant, AuthError> {
        self.require_enabled()?;
        let record = self
            .credentials
            .get(credential.id())
            .ok_or(AuthError::CredentialUnavailable)?;
        if !constant_time_digest_matches(credential.secret_bytes(), &record.digest) {
            return Err(AuthError::CredentialUnavailable);
        }
        if &record.client_id != client_id {
            return Err(AuthError::CredentialBindingMismatch);
        }
        if let Some(expected_host_id) = expected_host_id
            && let Some(host_id) = self.host_id()
            && host_id != expected_host_id
        {
            return Err(AuthError::HostMismatch);
        }
        let now = self.clock.now_unix_seconds();
        if now >= record.expires_at {
            return Err(AuthError::CredentialExpired);
        }
        let may_switch = record.capabilities.iter().any(|capability| {
            matches!(
                capability.as_str(),
                protocol_wire::capability::HOST_MANAGE
                    | protocol_wire::capability::WORKSPACES_SWITCH
            )
        });
        let granted_workspace = match workspace_id {
            Some(requested) => {
                if may_switch {
                    // 切り替え可能でも、Host に登録されていない ID は受け付けない。
                    if let Some(resolver) = &self.resolver
                        && !resolver.contains(requested)
                    {
                        return Err(AuthError::WorkspaceUnavailable);
                    }
                    requested.clone()
                } else if record.workspace_id.as_ref() == Some(requested) {
                    requested.clone()
                } else {
                    return Err(AuthError::WorkspaceMismatch);
                }
            }
            None => match &record.workspace_id {
                Some(workspace_id) => workspace_id.clone(),
                None if may_switch => self
                    .resolver
                    .as_ref()
                    .and_then(|resolver| resolver.primary_workspace())
                    .ok_or(AuthError::WorkspaceUnavailable)?,
                None => return Err(AuthError::WorkspaceUnavailable),
            },
        };
        let record_client_id = record.client_id.clone();
        let granted_capabilities = record.capabilities.clone();
        self.ensure_device(&record_client_id, record_client_id.as_str(), "token")?;
        let session_id = self.generate_session_id()?;
        let grant = SessionGrant::from_authenticated(
            session_id.clone(),
            granted_workspace,
            granted_capabilities,
        );
        self.sessions.insert(
            session_id,
            SessionOwner::Credential(credential.id().clone()),
        );
        Ok(grant)
    }
}
