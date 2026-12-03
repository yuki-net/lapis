use super::*;

#[derive(Default)]
struct CountingWeb(std::sync::atomic::AtomicUsize);

impl WebAccessControl for CountingWeb {
    fn invite(&self, _: &std::path::Path, _: &str) -> Result<zeroize::Zeroizing<String>, String> {
        Ok(zeroize::Zeroizing::new(String::new()))
    }
    fn devices(&self, _: &std::path::Path) -> Result<Vec<client_state::HostDevice>, String> {
        self.0.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(Vec::new())
    }
    fn revoke(&self, _: &std::path::Path, _: &str) -> Result<(), String> {
        Ok(())
    }
}

/// ページを開いたときの再取得は、ページ ID ではなく宣言の `on_open` から実行する。
#[gpui::test]
fn selecting_a_page_with_the_refresh_action_reloads_web_devices(cx: &mut gpui::TestAppContext) {
    let control = Arc::new(CountingWeb::default());
    let feature = cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        SettingsCoordinator::init(
            client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap(),
            cx,
        );
        let control: Arc<dyn WebAccessControl> = control.clone();
        let feature = cx.new(|cx| SettingsFeature::with_web_access(cx, None, Some(control)));
        feature.update(cx, |feature, cx| {
            feature.set_workspace(Some(PathBuf::from("workspace")), None, cx);
        });
        feature
    });
    let wait = |cx: &mut gpui::TestAppContext| {
        let deadline = crate::time::Instant::now() + std::time::Duration::from_secs(5);
        while cx.update(|cx| feature.read(cx).web.as_ref().unwrap().busy) {
            assert!(crate::time::Instant::now() < deadline);
            cx.run_until_parked();
            std::thread::yield_now();
        }
    };
    wait(cx);
    let page = protocol_types::settings::catalog()
        .pages()
        .iter()
        .find(|page| page.on_open == Some(protocol_types::settings::PageAction::RefreshWeb))
        .expect("再取得を宣言したページがある");
    let page = page.id;
    let before = control.0.load(std::sync::atomic::Ordering::SeqCst);
    feature.update(cx, |feature, cx| feature.select_page(page, cx));
    wait(cx);
    let after = control.0.load(std::sync::atomic::Ordering::SeqCst);
    assert!(after > before, "選択時に端末一覧を取り直す");
}

/// 検索で先頭ページが変わったときも on_open を通し、同じページの間は再取得しない。
#[gpui::test]
fn search_driven_page_change_runs_the_open_action_once(cx: &mut gpui::TestAppContext) {
    let control = Arc::new(CountingWeb::default());
    let feature = cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        SettingsCoordinator::init(
            client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap(),
            cx,
        );
        let control: Arc<dyn WebAccessControl> = control.clone();
        let feature = cx.new(|cx| SettingsFeature::with_web_access(cx, None, Some(control)));
        feature.update(cx, |feature, cx| {
            feature.set_workspace(Some(PathBuf::from("workspace")), None, cx);
        });
        feature
    });
    let wait = |cx: &mut gpui::TestAppContext| {
        let deadline = crate::time::Instant::now() + std::time::Duration::from_secs(5);
        while cx.update(|cx| feature.read(cx).web.as_ref().unwrap().busy) {
            assert!(crate::time::Instant::now() < deadline);
            cx.run_until_parked();
            std::thread::yield_now();
        }
    };
    wait(cx);
    let search = cx.update(|cx| feature.read(cx).search.clone());
    let before = control.0.load(std::sync::atomic::Ordering::SeqCst);
    cx.update(|cx| {
        search.update(cx, |search, cx| search.set_text("web devices".into(), cx));
    });
    cx.run_until_parked();
    wait(cx);
    let after = control.0.load(std::sync::atomic::Ordering::SeqCst);
    cx.update(|cx| {
        assert_eq!(feature.read(cx).page, "host.web");
        assert_eq!(after, before + 1, "検索で先頭ページが変わると再取得する");
    });

    cx.update(|cx| {
        search.update(cx, |search, cx| search.set_text("web devices ".into(), cx));
    });
    cx.run_until_parked();
    wait(cx);
    let after_second = control.0.load(std::sync::atomic::Ordering::SeqCst);
    cx.update(|cx| {
        assert_eq!(feature.read(cx).page, "host.web");
        assert_eq!(after_second, after, "同じページの間は再取得しない");
    });
}

#[gpui::test]
fn web_invitation_uses_the_configured_page_url(cx: &mut gpui::TestAppContext) {
    let control = Arc::new(TestWeb::default());
    let feature = cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        SettingsCoordinator::init(
            client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap(),
            cx,
        );
        let control: Arc<dyn WebAccessControl> = control.clone();
        let feature = cx.new(|cx| SettingsFeature::with_web_access(cx, None, Some(control)));
        feature.update(cx, |feature, cx| {
            feature.set_workspace(Some(PathBuf::from("workspace")), None, cx);
            feature.select_page("host.web", cx);
        });
        feature
    });
    let wait = |cx: &mut gpui::TestAppContext| {
        let deadline = crate::time::Instant::now() + std::time::Duration::from_secs(5);
        while cx.update(|cx| feature.read(cx).web.as_ref().unwrap().busy) {
            assert!(crate::time::Instant::now() < deadline);
            cx.run_until_parked();
            std::thread::yield_now();
        }
    };
    wait(cx);
    // 未設定なら既定ポートの loopback がページ URL になる。
    cx.update(|cx| {
        assert_eq!(feature.read(cx).web_page_url(), "http://localhost:4747/");
        feature.update(cx, |feature, cx| {
            feature.web_request(WebOperation::Invite, cx)
        })
    });
    wait(cx);
    cx.update(|cx| {
        assert_eq!(
            feature.read(cx).web.as_ref().unwrap().connection_url.as_deref(),
            Some(
                format!(
                    "http://localhost:4747/#/connect?host=127.0.0.1:4787&name=snowfairy-host&sha256={}&token={}",
                    "0".repeat(64),
                    "ab".repeat(32)
                )
                .as_str()
            )
        );
        assert_eq!(
            control.0.lock().unwrap().as_slice(),
            ["http://localhost:4747/".to_owned()]
        );
    });
    // 保存したページ URL があればそちらが使われる。
    feature.update(cx, |feature, cx| {
        feature.choose(
            protocol_types::settings::WEB_PAGE_URL,
            SettingValue::text("http://100.64.1.23:4747/"),
            cx,
        );
    });
    wait_for_settings(cx);
    cx.update(|cx| {
        assert_eq!(feature.read(cx).web_page_url(), "http://100.64.1.23:4747/");
        feature.update(cx, |feature, cx| {
            feature.web_request(WebOperation::Invite, cx)
        })
    });
    wait(cx);
    cx.update(|cx| {
        let connection_url = feature
            .read(cx)
            .web
            .as_ref()
            .unwrap()
            .connection_url
            .clone()
            .expect("招待が発行されている");
        assert!(connection_url.starts_with("http://100.64.1.23:4747/#/connect?"));
    });
}

#[cfg(debug_assertions)]
#[gpui::test]
fn web_management_page_can_be_opened_from_settings_navigation(cx: &mut gpui::TestAppContext) {
    cx.update(|cx| {
        theme::init(&ThemeId::new("snowfairy.dark"), None, cx);
        SettingsCoordinator::init(
            client_state::SettingsSession::load(Arc::new(MemorySettings)).unwrap(),
            cx,
        );
    });
    let (feature, visual) = {
        let control: Arc<dyn WebAccessControl> = Arc::new(TestWeb::default());
        cx.add_window_view(|_, cx| SettingsFeature::with_web_access(cx, None, Some(control)))
    };
    feature.read_with(visual, |feature, _| {
        assert!(feature.web.is_some(), "Web service missing")
    });
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear();
    });
    assert!(
        visual.debug_bounds("main-settings-nav").is_some(),
        "settings navigation missing"
    );
    visual.update(|window, cx| {
        feature.read(cx).nav_scroll.handle().scroll_to_bottom();
        window.refresh();
        window.draw(cx).clear();
    });
    let button = visual
        .debug_bounds("settings-host-web")
        .expect("Web navigation");
    visual.simulate_click(button.center(), gpui::Modifiers::none());
    feature.read_with(visual, |feature, _| assert_eq!(feature.page, "host.web"));
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear();
    });
    // ページ配信の開始/停止ボタンは持たず、招待だけが出る。
    assert!(visual.debug_bounds("web-start").is_none());
    assert!(visual.debug_bounds("web-stop").is_none());
    assert!(visual.debug_bounds("web-invite").is_some());
}
