use super::*;

pub struct SettingsWatch(pub(super) Receiver<ResolvedSettings>);

impl SettingsWatch {
    pub fn try_recv(&self) -> Result<ResolvedSettings, TryRecvError> {
        self.0.try_recv()
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Result<ResolvedSettings, RecvTimeoutError> {
        self.0.recv_timeout(timeout)
    }
}
