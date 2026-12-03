use super::*;
use client_ui_kit::time::Instant;
use protocol_types::settings::{SettingsDocument, SettingsRepository, UI_SYNTAX_THEME, UI_THEME};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Default)]
struct Repository {
    saved: Mutex<Vec<SettingsDocument>>,
    fail_at: usize,
}

impl SettingsRepository for Repository {
    fn load(&self) -> Result<SettingsDocument, SettingsError> {
        Ok(SettingsDocument::empty(SettingsScope::User))
    }

    fn save(&self, value: &SettingsDocument) -> Result<(), SettingsError> {
        let mut saved = self.saved.lock().unwrap();
        saved.push(value.clone());
        if self.fail_at == saved.len() {
            return Err(SettingsError::new("save failed"));
        }
        Ok(())
    }
}

fn theme_change(theme: &str) -> Change {
    Change::set(UI_THEME, SettingValue::text(theme))
}

fn syntax_change(theme: protocol_types::settings::SyntaxTheme) -> Change {
    Change::set(UI_SYNTAX_THEME, SettingValue::text(theme.as_id()))
}

fn setup(
    cx: &mut gpui::TestAppContext,
    repository: Arc<Repository>,
) -> Entity<SettingsCoordinator> {
    cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        SettingsCoordinator::init(SettingsSession::load(repository).unwrap(), cx);
        SettingsCoordinator::shared(cx)
    })
}

fn drain(cx: &mut gpui::TestAppContext, coordinator: &Entity<SettingsCoordinator>) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while cx.update(|cx| !coordinator.read(cx).pending.is_empty()) {
        assert!(Instant::now() < deadline, "settings queue did not drain");
        cx.executor().advance_clock(Duration::from_millis(20));
        cx.run_until_parked();
        std::thread::yield_now();
    }
}

fn stored_theme(document: &SettingsDocument) -> Option<&str> {
    document.get(UI_THEME).and_then(SettingValue::as_text)
}

#[gpui::test]
fn reverse_and_repeated_changes_keep_request_order(cx: &mut gpui::TestAppContext) {
    let repository = Arc::new(Repository::default());
    let coordinator = setup(cx, repository.clone());
    cx.update(|cx| {
        coordinator.update(cx, |state, cx| {
            state.change(
                syntax_change(protocol_types::settings::SyntaxTheme::Zed),
                cx,
            );
            state.change(theme_change("snowfairy.white"), cx);
            state.change(theme_change("snowfairy.dark"), cx);
            state.change(theme_change("snowfairy.white"), cx);
        })
    });
    drain(cx, &coordinator);
    cx.update(|cx| {
        let state = coordinator.read(cx);
        assert_eq!(state.values.theme(), "snowfairy.white");
        assert_eq!(
            state.values.syntax_theme(),
            Some(protocol_types::settings::SyntaxTheme::Zed)
        );
    });
    let saved = repository.saved.lock().unwrap();
    assert_eq!(saved.len(), 4);
    assert_eq!(stored_theme(saved.last().unwrap()), Some("snowfairy.white"));
}

#[gpui::test]
fn failure_replays_later_pending_changes(cx: &mut gpui::TestAppContext) {
    let repository = Arc::new(Repository {
        fail_at: 1,
        ..Default::default()
    });
    let coordinator = setup(cx, repository.clone());
    cx.update(|cx| {
        coordinator.update(cx, |state, cx| {
            state.change(theme_change("snowfairy.white"), cx);
            state.change(
                syntax_change(protocol_types::settings::SyntaxTheme::Zed),
                cx,
            );
        })
    });
    drain(cx, &coordinator);
    cx.update(|cx| {
        let state = coordinator.read(cx);
        assert_eq!(state.values.theme(), "snowfairy.dark");
        assert_eq!(
            state.values.syntax_theme(),
            Some(protocol_types::settings::SyntaxTheme::Zed)
        );
    });
    assert_eq!(repository.saved.lock().unwrap().len(), 2);
}

#[gpui::test]
fn full_queue_rejects_without_changing_optimistic_state(cx: &mut gpui::TestAppContext) {
    let coordinator = setup(cx, Arc::new(Repository::default()));
    cx.update(|cx| {
        coordinator.update(cx, |state, cx| {
            for _ in 0..CAPACITY {
                state.change(
                    syntax_change(protocol_types::settings::SyntaxTheme::Zed),
                    cx,
                );
            }
            state.change(theme_change("snowfairy.white"), cx);
            assert_eq!(state.values.theme(), "snowfairy.dark");
            assert!(!state.message.is_empty());
            assert_eq!(state.pending.len(), CAPACITY);
        })
    });
    drain(cx, &coordinator);
}

#[gpui::test]
fn last_window_quit_waits_for_accepted_saves(cx: &mut gpui::TestAppContext) {
    let repository = Arc::new(Repository::default());
    let coordinator = setup(cx, repository.clone());
    cx.update(|cx| {
        coordinator.update(cx, |state, cx| {
            state.change(theme_change("snowfairy.white"), cx);
            state.change(
                syntax_change(protocol_types::settings::SyntaxTheme::Zed),
                cx,
            );
            state.quit_after_pending(cx);
            assert!(state.quit_when_idle);
            assert_eq!(state.pending.len(), 2);
        })
    });
    drain(cx, &coordinator);
    cx.update(|cx| {
        let state = coordinator.read(cx);
        assert!(!state.quit_when_idle);
        assert_eq!(state.confirmed.theme(), "snowfairy.white");
        assert_eq!(
            state.confirmed.syntax_theme(),
            Some(protocol_types::settings::SyntaxTheme::Zed)
        );
    });
    assert_eq!(repository.saved.lock().unwrap().len(), 2);
}

#[gpui::test]
fn application_quit_waits_for_in_flight_and_queued_saves(cx: &mut gpui::TestAppContext) {
    use std::future::Future;
    use std::sync::mpsc;
    use std::task::{Context as TaskContext, Poll, Waker};

    struct GatedRepository {
        saved: Mutex<Vec<SettingsDocument>>,
        started: mpsc::Sender<()>,
        release: Mutex<mpsc::Receiver<()>>,
    }
    impl SettingsRepository for GatedRepository {
        fn load(&self) -> Result<SettingsDocument, SettingsError> {
            Ok(SettingsDocument::empty(SettingsScope::User))
        }
        fn save(&self, value: &SettingsDocument) -> Result<(), SettingsError> {
            if self.saved.lock().unwrap().is_empty() {
                self.started.send(()).unwrap();
                self.release.lock().unwrap().recv().unwrap();
            }
            self.saved.lock().unwrap().push(value.clone());
            Ok(())
        }
    }

    let (started, started_rx) = mpsc::channel();
    let (release, release_rx) = mpsc::channel();
    let repository = Arc::new(GatedRepository {
        saved: Mutex::new(Vec::new()),
        started,
        release: Mutex::new(release_rx),
    });
    let coordinator = cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        SettingsCoordinator::init(SettingsSession::load(repository.clone()).unwrap(), cx);
        SettingsCoordinator::shared(cx)
    });
    let mut shutdown = Box::pin(cx.update(|cx| {
        coordinator.update(cx, |state, cx| {
            state.change(theme_change("snowfairy.white"), cx);
            state.change(
                syntax_change(protocol_types::settings::SyntaxTheme::Zed),
                cx,
            );
            state.wait_for_shutdown_saves()
        })
    }));
    started_rx.recv_timeout(Duration::from_secs(3)).unwrap();
    let mut task_cx = TaskContext::from_waker(Waker::noop());
    assert!(matches!(
        shutdown.as_mut().poll(&mut task_cx),
        Poll::Pending
    ));
    assert!(repository.saved.lock().unwrap().is_empty());
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        cx.executor().advance_clock(Duration::from_millis(10));
        cx.run_until_parked();
        if shutdown.as_mut().poll(&mut task_cx).is_ready() {
            break;
        }
        assert!(Instant::now() < deadline, "shutdown did not wait for saves");
        std::thread::yield_now();
    }
    let saved = repository.saved.lock().unwrap();
    assert_eq!(saved.len(), 2);
    assert_eq!(stored_theme(saved.last().unwrap()), Some("snowfairy.white"));
    assert_eq!(
        saved
            .last()
            .unwrap()
            .get(UI_SYNTAX_THEME)
            .and_then(SettingValue::as_text),
        Some("zed")
    );
}

#[gpui::test]
fn failed_change_does_not_undo_prior_success_or_newer_pending(cx: &mut gpui::TestAppContext) {
    let repository = Arc::new(Repository {
        fail_at: 2,
        ..Default::default()
    });
    let coordinator = setup(cx, repository);
    cx.update(|cx| {
        coordinator.update(cx, |state, cx| {
            state.change(
                syntax_change(protocol_types::settings::SyntaxTheme::Zed),
                cx,
            );
            state.change(theme_change("snowfairy.white"), cx);
            state.change(
                Change::set(
                    protocol_types::settings::UI_LOCALE,
                    SettingValue::text("ja-JP"),
                ),
                cx,
            );
        })
    });
    drain(cx, &coordinator);
    cx.update(|cx| {
        let values = &coordinator.read(cx).values;
        assert_eq!(values.theme(), "snowfairy.dark");
        assert_eq!(
            values.syntax_theme(),
            Some(protocol_types::settings::SyntaxTheme::Zed)
        );
        assert_eq!(values.locale().as_str(), "ja-JP");
    });
}
