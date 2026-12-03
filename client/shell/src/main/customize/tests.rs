use super::*;

struct DocumentFixture;

impl Render for DocumentFixture {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

fn fixture(cx: &mut gpui::TestAppContext) -> (gpui::Entity<Shell>, &mut gpui::VisualTestContext) {
    fixture_with_registry(crate::test_support::registry(), cx)
}

fn fixture_with_registry(
    registry: crate::extension_ui::FeatureRegistry,
    cx: &mut gpui::TestAppContext,
) -> (gpui::Entity<Shell>, &mut gpui::VisualTestContext) {
    cx.update(|cx| {
        client_ui_kit::theme::init(
            &protocol_types::extension_ui::ThemeId::new("snowfairy.dark"),
            None,
            cx,
        )
    });
    cx.add_window_view(|_, cx| {
        let document = cx.new(|_| DocumentFixture);
        Shell::new(document.into(), HashMap::new(), registry, cx)
    })
}

fn draw(visual: &mut gpui::VisualTestContext) {
    visual.update(|window, cx| {
        window.refresh();
        window.draw(cx).clear();
    });
}

fn open_customizer(shell: &gpui::Entity<Shell>, visual: &mut gpui::VisualTestContext) {
    draw(visual);
    let header = visual
        .debug_bounds("app-header")
        .expect("header is rendered");
    visual.simulate_mouse_down(header.center(), MouseButton::Right, gpui::Modifiers::none());
    visual.simulate_mouse_up(header.center(), MouseButton::Right, gpui::Modifiers::none());
    draw(visual);
    assert!(
        shell.read_with(visual, |shell, _| shell.customize_open),
        "right click opens customization"
    );
    assert!(visual.debug_bounds("chrome-customizer").is_some());
    assert!(visual.debug_bounds("chrome-palette").is_some());
}

#[gpui::test]
fn right_click_on_the_header_opens_the_customizer(cx: &mut gpui::TestAppContext) {
    let (shell, visual) = fixture(cx);
    visual.simulate_resize(gpui::size(px(900.0), px(600.0)));
    open_customizer(&shell, visual);
}

#[gpui::test]
fn escape_closes_the_customizer(cx: &mut gpui::TestAppContext) {
    let (shell, visual) = fixture(cx);
    visual.simulate_resize(gpui::size(px(900.0), px(600.0)));
    open_customizer(&shell, visual);
    visual.simulate_keystrokes("escape");
    draw(visual);
    assert!(!shell.read_with(visual, |shell, _| shell.customize_open));
}

#[gpui::test]
fn pressing_a_bar_item_keeps_the_customizer_open(cx: &mut gpui::TestAppContext) {
    let (shell, visual) = fixture(cx);
    visual.simulate_resize(gpui::size(px(900.0), px(600.0)));
    open_customizer(&shell, visual);
    let search = visual
        .debug_bounds("header-search")
        .expect("top bar search is rendered");
    visual.simulate_mouse_down(search.center(), MouseButton::Left, gpui::Modifiers::none());
    draw(visual);
    assert!(
        shell.read_with(visual, |shell, _| shell.customize_open),
        "bar-side drag must not be closed by the floating panel"
    );
    visual.simulate_mouse_up(search.center(), MouseButton::Left, gpui::Modifiers::none());
}

#[gpui::test]
fn custom_shortcut_picker_adds_an_item(cx: &mut gpui::TestAppContext) {
    let (shell, visual) = fixture(cx);
    visual.simulate_resize(gpui::size(px(900.0), px(700.0)));
    open_customizer(&shell, visual);
    let add = visual
        .debug_bounds("chrome-add-custom-shortcut")
        .expect("add shortcut button");
    visual.simulate_click(add.center(), gpui::Modifiers::none());
    draw(visual);
    assert!(shell.read_with(visual, |shell, _| shell.custom_shortcut_picker.is_some()));
    let candidate = visual
        .debug_bounds("chrome-shortcut-candidate-0")
        .expect("first candidate");
    visual.simulate_click(candidate.center(), gpui::Modifiers::none());
    draw(visual);
    assert_eq!(
        shell.read_with(visual, |shell, _| shell
            .shell
            .chrome
            .custom_shortcuts()
            .len()),
        1
    );
    assert!(shell.read_with(visual, |shell, _| shell.custom_shortcut_picker.is_none()));
}

#[gpui::test]
fn two_column_sidebar_uses_the_documented_height(cx: &mut gpui::TestAppContext) {
    let (shell, visual) = fixture(cx);
    visual.simulate_resize(gpui::size(px(900.0), px(700.0)));
    visual.update(|_, cx| {
        shell.update(cx, |shell, cx| {
            for view in ["a", "b", "c"] {
                let _ = shell
                    .shell
                    .layout
                    .open_tab(ZonePosition::Left, PanelTab::tool(view));
            }
            shell
                .shell
                .chrome
                .set_sidebar_columns(protocol_types::extension_ui::SidebarColumns::Two);
            cx.notify();
        });
    });
    draw(visual);
    let header = visual
        .debug_bounds("panel-header-left")
        .expect("left panel header");
    // files + a + b + c + add = 5 セル → 3 行。
    assert_eq!(f32::from(header.size.height), 3.0 * 22.0 + 2.0 * 2.0 + 6.0);
}

#[gpui::test]
fn extension_view_custom_shortcut_keeps_the_resolved_label(cx: &mut gpui::TestAppContext) {
    let (shell, visual) = fixture(cx);
    visual.update(|_, cx| {
        shell.update(cx, |shell, _| {
            let id = shell
                .shell
                .chrome
                .add_custom_shortcut(
                    "extensions.example.view-title".into(),
                    Some("Extension View".into()),
                    "extensions.example.open".into(),
                    "panel".into(),
                    ChromeSurface::TopBar,
                )
                .expect("custom shortcut");
            let slot = shell
                .shell
                .chrome
                .slots(ChromeSurface::TopBar, ChromeRegion::End)
                .into_iter()
                .find(|slot| slot.id == id)
                .expect("placed slot");
            assert_eq!(shell.chrome_slot_label(&slot), "Extension View");
        });
    });
}

#[gpui::test]
fn picker_candidate_for_an_extension_view_keeps_the_resolved_label(cx: &mut gpui::TestAppContext) {
    let mut registry = crate::test_support::registry();
    let descriptor = protocol_types::extension_ui::FeatureDescriptor::core("dev.example.extension")
        .contributes(protocol_types::extension_ui::UiContribution::view(
            "dev.example.view",
            protocol_types::extension_ui::UiSlot::ToolDock,
            "dev.example.view-title",
            "panel",
            0,
        ));
    registry.register(descriptor).unwrap();
    assert!(
        registry.set_view_open_command("dev.example.view".into(), Some("dev.example.open".into()))
    );
    let (shell, visual) = fixture_with_registry(registry, cx);
    visual.update(|_, cx| {
        let view = cx.new(|_| DocumentFixture);
        shell.update(cx, |shell, cx| {
            shell
                .feature_registry
                .register_shared_view("dev.example.view".into(), view.into());
            cx.notify();
        });
        shell.update(cx, |shell, _| {
            let candidate = shell
                .shortcut_candidates()
                .into_iter()
                .find(|(_, _, _, command, _)| command.as_str() == "dev.example.open")
                .expect("extension view candidate");
            let (display, label, resolved, command, icon) = candidate;
            assert!(
                resolved.is_some(),
                "extension view keeps its resolved display label"
            );
            let id = shell
                .shell
                .chrome
                .add_custom_shortcut(label, resolved, command, icon, ChromeSurface::TopBar)
                .expect("custom shortcut");
            let slot = shell
                .shell
                .chrome
                .slots(ChromeSurface::TopBar, ChromeRegion::End)
                .into_iter()
                .find(|slot| slot.id == id)
                .expect("placed slot");
            assert_eq!(shell.chrome_slot_label(&slot), display);
        });
    });
}

#[gpui::test]
fn dropping_an_item_onto_itself_keeps_the_layout(cx: &mut gpui::TestAppContext) {
    let (shell, visual) = fixture(cx);
    visual.update(|_, cx| {
        shell.update(cx, |shell, cx| {
            let before = shell.shell.chrome.all_slots();
            shell.drop_chrome_item(
                &DraggedChromeItem {
                    id: "chrome.status".into(),
                },
                ChromeSurface::BottomBar,
                ChromeRegion::Center,
                Some("chrome.status"),
                cx,
            );
            assert_eq!(shell.shell.chrome.all_slots(), before);
        });
    });
}
