use super::*;

impl<C: Clock, R: RandomSource> RemoteAuth<C, R> {
    pub fn begin_pairing(&mut self, workspace_id: WorkspaceId) -> Result<PairingToken, AuthError> {
        self.begin_pairing_inner(workspace_id, PairingScope::Workspace)
    }

    /// Host所有者が明示した場合だけ、登録済みWorkspaceを切り替えられる招待を発行する。
    pub fn begin_user_session_pairing(
        &mut self,
        workspace_id: WorkspaceId,
    ) -> Result<PairingToken, AuthError> {
        self.begin_pairing_inner(workspace_id, PairingScope::User)
    }

    /// 管理Hostの起動元だけが使用する所有者用credentialの発行経路。
    pub fn begin_owner_pairing(
        &mut self,
        workspace_id: WorkspaceId,
    ) -> Result<PairingToken, AuthError> {
        self.begin_pairing_inner(workspace_id, PairingScope::Owner)
    }

    pub(super) fn begin_pairing_inner(
        &mut self,
        workspace_id: WorkspaceId,
        scope: PairingScope,
    ) -> Result<PairingToken, AuthError> {
        self.require_enabled()?;
        let now = self.clock.now_unix_seconds();
        self.pairings.retain(|_, pairing| pairing.expires_at > now);
        if self.pairings.len() >= MAX_PENDING_PAIRINGS {
            return Err(AuthError::CapacityReached);
        }
        for _ in 0..4 {
            let token = PairingToken::generate(&mut self.random).map_err(AuthError::Random)?;
            let token_digest = digest(secret_from_token(&token));
            if self.pairings.contains_key(&token_digest) {
                continue;
            }
            self.pairings.insert(
                token_digest,
                PendingPairing {
                    workspace_id,
                    expires_at: self.expiry(self.config.pairing_lifetime.seconds()),
                    scope,
                },
            );
            return Ok(token);
        }
        Err(AuthError::Random(RandomError))
    }

    /// 発行済みトークンの期限（unix 秒）。未発行・失効済みなら `None`。
    ///
    /// 招待の材料へ載せる期限を、照合と同じ時計から取る。
    pub fn pairing_expires_at(&self, token: &PairingToken) -> Option<u64> {
        self.pairings
            .get(&digest(secret_from_token(token)))
            .map(|pairing| pairing.expires_at)
    }

    pub fn complete_pairing(
        &mut self,
        token: &PairingToken,
        client_id: &ClientId,
        requested_capabilities: &CapabilitySet,
    ) -> Result<CredentialHandle, AuthError> {
        self.require_enabled()?;
        let token_digest = digest(secret_from_token(token));
        let pairing = self
            .pairings
            .remove(&token_digest)
            .ok_or(AuthError::PairingUnavailable)?;
        if self.clock.now_unix_seconds() >= pairing.expires_at {
            return Err(AuthError::PairingUnavailable);
        }
        self.purge_expired_credentials();
        if self.credentials.len() >= MAX_CREDENTIALS {
            return Err(AuthError::CapacityReached);
        }
        let id = self.generate_credential_id()?;
        let mut secret = [0; SECRET_BYTES];
        self.random
            .fill_bytes(&mut secret)
            .map_err(AuthError::Random)?;
        let granted = requested_capabilities.intersection(self.policy.allowed_capabilities());
        let capabilities = CapabilitySet::try_new(
            granted
                .iter()
                .filter(|capability| match pairing.scope {
                    PairingScope::Workspace => {
                        !capability.as_str().starts_with("host.")
                            && !matches!(
                                capability.as_str(),
                                protocol_wire::capability::WORKSPACES_SWITCH
                                    | protocol_wire::capability::WORKSPACES_REGISTER
                            )
                    }
                    PairingScope::User => !capability.as_str().starts_with("host."),
                    PairingScope::Owner => true,
                })
                .cloned(),
        )
        .expect("intersection cannot exceed capability limit");
        // Workspace を切り替えられる credential は接続先を固定しない。
        // ゲスト等の Workspace 限定 credential は pairing 先へ固定したままにする。
        let switchable = capabilities.iter().any(|capability| {
            matches!(
                capability.as_str(),
                protocol_wire::capability::HOST_MANAGE
                    | protocol_wire::capability::WORKSPACES_SWITCH
            )
        });
        let workspace_id = (!switchable).then_some(pairing.workspace_id);
        let record = CredentialRecord {
            client_id: client_id.clone(),
            workspace_id,
            capabilities,
            digest: digest(&secret),
            expires_at: self.expiry(self.config.credential_lifetime.seconds()),
        };
        self.credentials.insert(id.clone(), record);
        Ok(CredentialHandle::new(id, std::mem::take(&mut secret)))
    }

    /// Pairing tokenに結び付いたWorkspaceでcredential発行とsession確立を一体で行う。
    ///
    /// `workspace_id` は Client が明示した接続先。切り替えられる credential はこれを
    /// 使い、pairing 先に固定された credential は一致しない要求を拒否する。
    pub fn complete_pairing_and_authenticate(
        &mut self,
        token: &PairingToken,
        hello: &HelloRequest,
        workspace_id: Option<&WorkspaceId>,
        requested_capabilities: &CapabilitySet,
    ) -> Result<(CredentialHandle, SessionGrant), AuthError> {
        let credential = self.complete_pairing(token, &hello.client_id, requested_capabilities)?;
        if let Err(error) = self.ensure_token_device(hello) {
            self.revoke(credential.id());
            return Err(error);
        }
        let authenticated = match workspace_id {
            Some(workspace_id) => {
                self.authenticate_with_host(&credential, &hello.client_id, workspace_id, None)
            }
            None => self.authenticate_auto(&credential, &hello.client_id),
        };
        match authenticated {
            Ok(grant) => {
                if let Err(error) = self.persist_state() {
                    self.revoke(credential.id());
                    return Err(error);
                }
                Ok((credential, grant))
            }
            Err(error) => {
                self.revoke(credential.id());
                Err(error)
            }
        }
    }
}
