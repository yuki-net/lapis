pub(super) use super::super::*;
pub(super) use protocol_wire::{
    CURRENT_PROTOCOL, CapabilityId, ClientKind, ProtocolRange, capability,
};

pub(crate) fn hello(client_id: &str) -> HelloRequest {
    HelloRequest {
        protocol: ProtocolRange::exact(CURRENT_PROTOCOL),
        client_id: ClientId::try_new(client_id).unwrap(),
        client_name: "Web".to_owned(),
        client_kind: ClientKind::Desktop,
        requested_capabilities: CapabilitySet::default(),
    }
}

#[derive(Clone, Debug)]
pub(crate) struct TestClock(pub(crate) u64);

impl Clock for TestClock {
    fn now_unix_seconds(&self) -> u64 {
        self.0
    }
}

pub(crate) struct TestRandom {
    pub(crate) next: u8,
}

impl RandomSource for TestRandom {
    fn fill_bytes(&mut self, destination: &mut [u8]) -> Result<(), RandomError> {
        for byte in destination {
            *byte = self.next;
            self.next = self.next.wrapping_add(1);
        }
        Ok(())
    }
}

pub(crate) fn setup() -> RemoteAuth<TestClock, TestRandom> {
    let files = CapabilityId::try_new(capability::FILES_READ).unwrap();
    RemoteAuth::new(
        TestClock(100),
        TestRandom { next: 1 },
        AuthConfig::new(
            PairingLifetime::new(10).unwrap(),
            CredentialLifetime::new(20).unwrap(),
        ),
        AuthPolicy::new(CapabilitySet::try_new([files]).unwrap()),
    )
}

/// 承認待ちのまま保存された device。承認されるまで接続を拒否する。
pub(crate) fn pending_device(client_id: &str) -> StoredDevice {
    StoredDevice {
        id: format!("device-{client_id}"),
        client_id: client_id.to_owned(),
        name: "Web".to_owned(),
        kind: "desktop".to_owned(),
        status: DeviceStatus::Pending,
        created_at: 100,
        last_seen_at: 100,
        approved_at: None,
        revoked_at: None,
    }
}

pub(crate) fn ids() -> (ClientId, WorkspaceId) {
    (
        ClientId::try_new("client-1").unwrap(),
        WorkspaceId::try_new("workspace-1").unwrap(),
    )
}

pub(crate) struct TestResolver {
    host_id: Option<String>,
    primary: Option<WorkspaceId>,
    registered: Vec<WorkspaceId>,
}

impl TestResolver {
    pub(crate) fn new(primary: WorkspaceId, registered: Vec<WorkspaceId>) -> Self {
        Self {
            host_id: Some("host-1".to_owned()),
            primary: Some(primary),
            registered,
        }
    }
}

impl WorkspaceResolver for TestResolver {
    fn host_id(&self) -> Option<String> {
        self.host_id.clone()
    }

    fn host_name(&self) -> Option<String> {
        Some("test-host".to_owned())
    }

    fn primary_workspace(&self) -> Option<WorkspaceId> {
        self.primary.clone()
    }

    fn contains(&self, workspace_id: &WorkspaceId) -> bool {
        self.registered.contains(workspace_id)
    }
}
