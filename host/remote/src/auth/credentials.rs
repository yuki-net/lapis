use super::*;

impl<C: Clock, R: RandomSource> RemoteAuth<C, R> {
    pub fn export_credentials(&self) -> Vec<StoredCredential> {
        self.credentials
            .iter()
            .map(|(id, record)| StoredCredential {
                id: id.as_str().to_owned(),
                client_id: record.client_id.as_str().to_owned(),
                workspace_id: record
                    .workspace_id
                    .as_ref()
                    .map(|workspace| workspace.as_str().to_owned()),
                capabilities: record
                    .capabilities
                    .iter()
                    .map(|capability| capability.as_str().to_owned())
                    .collect(),
                digest: hex_encode(&record.digest),
                expires_at: record.expires_at,
            })
            .collect()
    }

    pub fn import_credentials(&mut self, records: Vec<StoredCredential>) {
        let now = self.clock.now_unix_seconds();
        for record in records {
            let Ok(id) = CredentialId::parse(record.id) else {
                continue;
            };
            let Ok(client_id) = ClientId::try_new(record.client_id) else {
                continue;
            };
            let workspace_id = match record.workspace_id {
                Some(value) => match WorkspaceId::try_new(value) {
                    Ok(workspace_id) => Some(workspace_id),
                    Err(_) => continue,
                },
                None => None,
            };
            let capabilities = record
                .capabilities
                .iter()
                .map(|capability| CapabilityId::try_new(capability.clone()))
                .collect::<Result<Vec<_>, _>>();
            let Ok(capabilities) = capabilities else {
                continue;
            };
            let Ok(capabilities) = CapabilitySet::try_new(capabilities) else {
                continue;
            };
            let Some(digest) = hex_decode(&record.digest) else {
                continue;
            };
            if record.expires_at <= now {
                continue;
            }
            self.credentials.insert(
                id,
                CredentialRecord {
                    client_id,
                    workspace_id,
                    capabilities,
                    digest,
                    expires_at: record.expires_at,
                },
            );
        }
    }

    /// 保存済み device を返す。承認 UI と永続化で使う。
    pub fn devices(&self) -> Vec<StoredDevice> {
        let mut devices = self.devices.values().cloned().collect::<Vec<_>>();
        devices.sort_by(|left, right| left.id.cmp(&right.id));
        devices
    }

    /// Session の端末 ID。失効済みの credential は返さない。
    pub fn session_client_id(&self, session_id: &SessionId) -> Option<&str> {
        match self.sessions.get(session_id)? {
            SessionOwner::Credential(id) => Some(self.credentials.get(id)?.client_id.as_str()),
            SessionOwner::Oidc(session) => Some(&session.client_id),
        }
    }

    /// 保存済み device をすべて返す。
    pub fn export_devices(&self) -> Vec<StoredDevice> {
        self.devices()
    }

    /// 永続化された device を読み込む。
    pub fn import_devices(&mut self, devices: Vec<StoredDevice>) {
        for device in devices {
            if device.id.is_empty() || device.client_id.is_empty() {
                continue;
            }
            self.devices.insert(device.client_id.clone(), device);
        }
    }

    /// 承認待ちの device を許可する。
    pub fn approve_device(&mut self, device_id: &str) -> bool {
        let now = self.clock.now_unix_seconds();
        let Some(device) = self
            .devices
            .values_mut()
            .find(|device| device.id == device_id)
        else {
            return false;
        };
        device.status = DeviceStatus::Approved;
        device.approved_at = Some(now);
        device.revoked_at = None;
        true
    }

    /// device を失効させ、その Client の credential と OIDC Session を破棄する。
    pub fn revoke_device(&mut self, device_id: &str) -> bool {
        let now = self.clock.now_unix_seconds();
        let Some(client_id) = self
            .devices
            .values()
            .find(|device| device.id == device_id)
            .map(|device| device.client_id.clone())
        else {
            return false;
        };
        if let Some(device) = self.devices.get_mut(&client_id) {
            device.status = DeviceStatus::Revoked;
            device.revoked_at = Some(now);
        }
        self.credentials
            .retain(|_, record| record.client_id.as_str() != client_id);
        self.sessions.retain(|_, owner| match owner {
            SessionOwner::Credential(_) => true,
            SessionOwner::Oidc(session) => session.client_id != client_id,
        });
        true
    }

    /// 失効結果の返却前に保存する。失敗時は認証を停止し、成功を通知しない。
    /// 永続化 I/O を含むため blocking worker で呼び出す。
    pub fn revoke_device_and_persist(&mut self, device_id: &str) -> Result<bool, AuthError> {
        let revoked = self.revoke_device(device_id);
        if revoked {
            self.persist_state()?;
        }
        Ok(revoked)
    }

    /// 明示的な pairing token で接続した Client を承認済み device として登録する。
    pub fn ensure_token_device(&mut self, hello: &HelloRequest) -> Result<(), AuthError> {
        self.ensure_device(
            &hello.client_id,
            &hello.client_name,
            &kind_label(hello.client_kind),
            true,
        )
    }

    pub(super) fn ensure_device(
        &mut self,
        client_id: &ClientId,
        name: &str,
        kind: &str,
        auto_approve: bool,
    ) -> Result<(), AuthError> {
        let now = self.clock.now_unix_seconds();
        if let Some(device) = self.devices.get_mut(client_id.as_str()) {
            device.last_seen_at = now;
            return match device.status {
                DeviceStatus::Approved => Ok(()),
                DeviceStatus::Pending => Err(AuthError::DeviceApprovalRequired),
                DeviceStatus::Revoked => Err(AuthError::DeviceRevoked),
            };
        }
        if self.devices.len() >= MAX_DEVICES {
            return Err(AuthError::CapacityReached);
        }
        let status = if auto_approve {
            DeviceStatus::Approved
        } else {
            DeviceStatus::Pending
        };
        let id = self.generate_device_id()?;
        let device = StoredDevice {
            id: id.clone(),
            client_id: client_id.as_str().to_owned(),
            name: name.to_owned(),
            kind: kind.to_owned(),
            status,
            created_at: now,
            last_seen_at: now,
            approved_at: (status == DeviceStatus::Approved).then_some(now),
            revoked_at: None,
        };
        self.devices.insert(device.client_id.clone(), device);
        if status == DeviceStatus::Pending {
            eprintln!("New device pending approval: {id} ({name})");
            Err(AuthError::DeviceApprovalRequired)
        } else {
            Ok(())
        }
    }

    pub(super) fn generate_device_id(&mut self) -> Result<String, AuthError> {
        for _ in 0..4 {
            let id = crate::credential::generate_id(&mut self.random).map_err(AuthError::Random)?;
            let id = format!("device-{}", id.as_str());
            if !self.devices.values().any(|device| device.id == id) {
                return Ok(id);
            }
        }
        Err(AuthError::Random(RandomError))
    }
}
