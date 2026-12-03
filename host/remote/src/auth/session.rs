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
        self.ensure_device(&record_client_id, record_client_id.as_str(), "token", true)?;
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

    /// OIDC ID Token を検証し、Host の Session を発行する。
    pub fn authenticate_oidc(
        &mut self,
        id_token: &str,
        hello: &HelloRequest,
        workspace_id: &WorkspaceId,
        requested_capabilities: &CapabilitySet,
    ) -> Result<(SessionGrant, String), AuthError> {
        self.require_enabled()?;
        let claims = {
            let verifier = self.oidc.as_ref().ok_or(AuthError::OidcUnavailable)?;
            verifier
                .verify(id_token)
                .map_err(|_| AuthError::OidcUnavailable)?
        };
        let now = self.clock.now_unix_seconds();
        if claims.expires_at <= now {
            return Err(AuthError::OidcUnavailable);
        }
        let auto_approve = self.config.auto_approve_oidc_devices;
        self.ensure_device(
            &hello.client_id,
            &hello.client_name,
            &kind_label(hello.client_kind),
            auto_approve,
        )?;
        let subject = claims.subject;
        let granted = requested_capabilities.intersection(self.policy.allowed_capabilities());
        let capabilities = CapabilitySet::try_new(
            granted
                .iter()
                .filter(|capability| !capability.as_str().starts_with("host."))
                .cloned(),
        )
        .expect("intersection cannot exceed capability limit");
        let expires_at = claims
            .expires_at
            .min(self.expiry(self.config.credential_lifetime.seconds()));
        let session_id = self.generate_session_id()?;
        let grant = SessionGrant::from_authenticated(
            session_id.clone(),
            workspace_id.clone(),
            capabilities.clone(),
        );
        self.sessions.insert(
            session_id,
            SessionOwner::Oidc(OidcSession {
                subject: subject.clone(),
                client_id: hello.client_id.as_str().to_owned(),
                workspace_id: workspace_id.clone(),
                capabilities,
                expires_at,
            }),
        );
        Ok((grant, subject))
    }
}
