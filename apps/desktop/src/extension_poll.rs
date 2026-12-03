//! 接続中に拡張 Host の状態変化を取り込む。
use std::{sync::mpsc, time::Duration};

use client_state::ExtensionContributionSession;
use protocol_wire::HostExtensionsListResponse;

/// 内容が変わらない取得でも、この間隔で宣言キャッシュの有効期限を更新する。
const CACHE_TOUCH_INTERVAL: Duration = Duration::from_secs(60 * 60);

pub(crate) fn run(
    session: ExtensionContributionSession,
    generation: u64,
    cancelled: mpsc::Receiver<()>,
    interval: Duration,
    declaration_cache: Option<client_state::DeclarationCache>,
    mut fetch: impl FnMut() -> Result<HostExtensionsListResponse, String>,
) {
    // 再接続前の最初の取得が失敗しても、直近の宣言で画面枠を維持する。
    let mut previous = declaration_cache
        .as_ref()
        .and_then(|cache| match cache.load() {
            Ok(restored) => restored,
            Err(error) => {
                eprintln!("宣言キャッシュを読めません: {error}");
                None
            }
        })
        .and_then(|restored| restored.response);
    if let Some(cached) = previous.clone()
        && session.apply(generation, cached).is_err()
    {
        previous = None;
    }
    let mut failed = false;
    let mut last_touch: Option<std::time::Instant> = None;
    while let Err(mpsc::TryRecvError::Empty) = cancelled.try_recv() {
        match fetch() {
            Ok(response) => {
                failed = false;
                if last_touch.is_none_or(|last| last.elapsed() >= CACHE_TOUCH_INTERVAL) {
                    if let Some(cache) = &declaration_cache
                        && let Err(error) = cache.touch_declarations()
                    {
                        eprintln!("宣言キャッシュの有効期限を更新できません: {error}");
                    }
                    last_touch = Some(std::time::Instant::now());
                }
                if previous.as_ref() != Some(&response) {
                    match session.apply(generation, response.clone()) {
                        Ok(true) => {
                            previous = Some(response.clone());
                            if let Some(cache) = &declaration_cache
                                && let Err(error) = cache.store_declarations(&response)
                            {
                                eprintln!("拡張宣言をキャッシュできません: {error}");
                            }
                        }
                        Ok(false) => break,
                        Err(error) => eprintln!("拡張宣言の適用に失敗しました: {error}"),
                    }
                }
            }
            Err(error) => {
                if !failed {
                    eprintln!("拡張宣言の取得に失敗しました: {error}");
                }
                // 直前の宣言は保持する。接続が戻ったら同じ内容でも再適用する。
                failed = true;
                previous = None;
            }
        }
        if !matches!(
            cancelled.recv_timeout(interval),
            Err(mpsc::RecvTimeoutError::Timeout)
        ) {
            break;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use client_state::SettingsSession;
    use protocol_types::settings::{
        SettingsDocument, SettingsError, SettingsRepository, SettingsScope,
    };
    use std::{sync::Arc, thread};

    struct Memory;
    impl SettingsRepository for Memory {
        fn load(&self) -> Result<SettingsDocument, SettingsError> {
            Ok(SettingsDocument::empty(SettingsScope::User))
        }
        fn save(&self, _: &SettingsDocument) -> Result<(), SettingsError> {
            Ok(())
        }
    }

    #[test]
    fn connection_loss_keeps_the_snapshot_and_recovery_reapplies_it() {
        let settings = SettingsSession::load(Arc::new(Memory)).unwrap();
        let session = settings.extension_contributions();
        let generation = session.begin_reload();
        let events = session.subscribe();
        let (source, responses) = mpsc::channel::<Result<HostExtensionsListResponse, String>>();
        let (stop, cancelled) = mpsc::channel();
        let worker_session = session.clone();
        let worker = thread::spawn(move || {
            run(
                worker_session,
                generation,
                cancelled,
                Duration::from_millis(1),
                None,
                || responses.recv().unwrap(),
            )
        });
        let timeout = Duration::from_secs(5);
        source
            .send(Ok(HostExtensionsListResponse::default()))
            .unwrap();
        assert!(events.recv_timeout(timeout).unwrap().is_some());
        source.send(Err("offline".into())).unwrap();
        // 切断中は最後の宣言を保持し、UI へ空を配らない。
        assert!(session.snapshot().is_some());
        source
            .send(Ok(HostExtensionsListResponse::default()))
            .unwrap();
        assert!(events.recv_timeout(timeout).unwrap().is_some());
        drop(stop);
        let _ = source.send(Ok(HostExtensionsListResponse::default()));
        worker.join().unwrap();
    }
}
