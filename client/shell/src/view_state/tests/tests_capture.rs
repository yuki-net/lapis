use super::*;

#[test]
fn chrome_layout_is_restored_locally_but_not_shared_with_other_clients() {
    let mut shell = ShellState::default();
    shell.chrome.set_bottom_bar_height(48.0);
    assert!(!shell.chrome.toggle_top_bar());
    let captured = capture_view_state(&shell);
    assert_eq!(
        captured.chrome.as_ref().map(|chrome| chrome.top_bar),
        Some(false)
    );
    assert!(captured.clone().for_shared_workbench().chrome.is_none());

    let mut restored = ShellState::default();
    apply_view_state(
        captured,
        &mut restored,
        &[],
        &crate::test_support::registry(),
    );
    assert!(!restored.chrome.top_bar_visible());
    assert_eq!(restored.chrome.layout().bottom_bar_height, 48.0);
}

#[test]
fn compact_captures_the_same_structure_as_wide() {
    let tab = PanelTab::tool(crate::ids::VIEW_SEARCH);
    let mut compact = ShellState::default();
    compact.layout_profile.set(LayoutProfile::Compact);
    compact
        .layout
        .open_tab(ZonePosition::Main, tab.clone())
        .unwrap();
    compact.layout.set_tab_pinned(&tab, true);
    let mut wide = ShellState::default();
    wide.layout_profile.set(LayoutProfile::Wide);
    wide.layout
        .open_tab(ZonePosition::Main, tab.clone())
        .unwrap();
    wide.layout.set_tab_pinned(&tab, true);

    let compact_layout = capture_view_state(&compact)
        .layout
        .expect("Compactも構造を共有する");
    let wide_layout = capture_view_state(&wide).layout.unwrap();
    assert_eq!(
        without_dimensions(&compact_layout),
        without_dimensions(&wide_layout)
    );
    assert_eq!(
        tab_order(&compact, &main_panel(&compact)),
        tab_order(&wide, &main_panel(&wide))
    );
    assert_eq!(tab_order(&compact, &main_panel(&compact)), vec![tab]);
}

#[test]
fn desktop_and_web_restore_the_same_tab_composition() {
    let document_a = document("doc-a");
    let document_b = document("doc-b");
    let documents = vec![document_a.clone(), document_b.clone()];
    let registry = crate::test_support::registry();
    let tab_a = PanelTab::Document(document_a.id.clone());
    let tab_b = PanelTab::Document(document_b.id.clone());
    let search = PanelTab::tool(crate::ids::VIEW_SEARCH);
    let files = PanelTab::tool(crate::ids::VIEW_FILES);

    let mut desktop = ShellState::default();
    desktop.layout_profile.set(LayoutProfile::Wide);
    desktop
        .layout
        .open_tab(ZonePosition::Main, tab_b.clone())
        .unwrap();
    desktop
        .layout
        .open_tab(ZonePosition::Main, tab_a.clone())
        .unwrap();
    assert!(desktop.layout.set_tab_pinned(&tab_a, true));
    desktop
        .layout
        .open_tab(ZonePosition::Right, search.clone())
        .unwrap();
    let files_panel = desktop.layout.find_tab(&files).unwrap();
    assert!(desktop.layout.set_panel_open(&files_panel, false));

    // Desktopの配置をJSON経由で渡し、Webが同じタブ構成を復元する。
    let shared: ConversationViewState = serde_json::from_str(
        &serde_json::to_string(&capture_view_state(&desktop).for_shared_workbench()).unwrap(),
    )
    .unwrap();
    let mut web = ShellState::default();
    web.layout_profile.set(LayoutProfile::Wide);
    apply_view_state(shared, &mut web, &documents, &registry);

    assert_eq!(shared_structure(&web), shared_structure(&desktop));
    assert_eq!(
        tab_order(&web, &main_panel(&web)),
        vec![tab_a.clone(), tab_b.clone()]
    );
    assert!(web.layout.tab_is_pinned(&tab_a));
    assert!(
        !web.layout
            .panel(&web.layout.find_tab(&files).unwrap())
            .unwrap()
            .open
    );

    // Webでタブを動かした構成もDesktopへ同じ形で反映する。
    web.layout
        .move_tab_to_zone(
            ZonePosition::Right,
            tab_b.clone(),
            ui_kit::time::Instant::now(),
        )
        .unwrap();
    apply_view_state(
        capture_view_state(&web).for_shared_workbench(),
        &mut desktop,
        &documents,
        &registry,
    );

    assert_eq!(shared_structure(&desktop), shared_structure(&web));
    assert_eq!(tab_order(&desktop, &main_panel(&desktop)), vec![tab_a]);
    let right = desktop.layout.find_tab(&search).unwrap();
    assert_eq!(tab_order(&desktop, &right), vec![search, tab_b]);
}

#[test]
fn shared_dimensions_are_ignored_and_local_dimensions_are_kept() {
    let registry = crate::test_support::registry();
    let mut local = ShellState::default();
    local.layout_profile.set(LayoutProfile::Wide);
    // この端末の寸法は共有値と独立に決まる。
    let maximum = f32::from(ui_kit::tokens::size::DEFAULT_WINDOW_WIDTH);
    assert!(
        local
            .layout
            .resize_zone(ZonePosition::Right, 0.24 * maximum, maximum, false)
    );
    let local_extent = zone(&capture_view_state(&local).layout.unwrap(), "right").extent_ratio;

    // 共有値の寸法は取り込まず、新しい配列の比率だけを採用する。
    apply_view_state(
        ConversationViewState {
            layout: Some(shared_layout(
                0.5,
                vec![0.3, 0.7],
                vec![document_ref("doc-a")],
                vec![true, true],
            )),
            ..Default::default()
        },
        &mut local,
        &document_set(&["doc-a", "doc-c", "doc-d", "doc-e"]),
        &registry,
    );
    let first = capture_view_state(&local).layout.unwrap();
    assert_eq!(zone(&first, "right").extent_ratio, local_extent);
    assert_eq!(arrangement_weights(&first, "right"), vec![0.3, 0.7]);

    // 別の端末が別の寸法と構成で共有しても、構造だけを取り込む。
    apply_view_state(
        ConversationViewState {
            layout: Some(shared_layout(
                0.4,
                vec![0.9, 0.1],
                vec![document_ref("doc-b"), document_ref("doc-a")],
                vec![true, false],
            )),
            ..Default::default()
        },
        &mut local,
        &document_set(&["doc-a", "doc-b", "doc-c", "doc-d", "doc-e"]),
        &registry,
    );
    let applied = capture_view_state(&local).layout.unwrap();
    assert_eq!(
        zone(&applied, "main").panels[0].tabs,
        vec![document_ref("doc-b"), document_ref("doc-a")]
    );
    assert!(!zone(&applied, "right").panels[1].open);
    assert_eq!(zone(&applied, "right").extent_ratio, local_extent);
    assert_eq!(arrangement_weights(&applied, "right"), vec![0.3, 0.7]);

    // Panel 数が変わる新しい構造では、共有側の比率をそのまま使う。
    apply_view_state(
        ConversationViewState {
            layout: Some(shared_layout(
                0.3,
                vec![0.2, 0.3, 0.5],
                vec![document_ref("doc-a")],
                vec![true, true, true],
            )),
            ..Default::default()
        },
        &mut local,
        &document_set(&["doc-a", "doc-c", "doc-d", "doc-e", "doc-f"]),
        &registry,
    );
    let restructured = capture_view_state(&local).layout.unwrap();
    assert_eq!(zone(&restructured, "right").extent_ratio, local_extent);
    assert_eq!(
        arrangement_weights(&restructured, "right"),
        vec![0.2, 0.3, 0.5]
    );
}

#[test]
fn compact_view_restores_its_structure_on_a_wide_shell() {
    let documents = vec![document("doc-a")];
    let registry = crate::test_support::registry();
    let mut compact = ShellState::default();
    compact.layout_profile.set(LayoutProfile::Compact);
    compact
        .layout
        .open_tab(
            ZonePosition::Main,
            PanelTab::Document(documents[0].id.clone()),
        )
        .unwrap();
    let expected = shared_structure(&compact);
    assert!(!zone(&expected, "left").panels.is_empty());

    let shared = capture_view_state(&compact).for_shared_workbench();
    let mut wide = ShellState::default();
    wide.layout_profile.set(LayoutProfile::Wide);
    apply_view_state(shared, &mut wide, &documents, &registry);

    assert!(wide.layout.valid());
    assert_eq!(shared_structure(&wide), expected);
    assert_eq!(
        tab_order(&compact, &main_panel(&compact)),
        tab_order(&wide, &main_panel(&wide))
    );
}

#[test]
fn active_tab_stays_independent_per_client() {
    let document_a = document("doc-a");
    let document_b = document("doc-b");
    let documents = vec![document_a.clone(), document_b.clone()];
    let registry = crate::test_support::registry();
    let tab_a = PanelTab::Document(document_a.id.clone());
    let tab_b = PanelTab::Document(document_b.id.clone());

    let mut desktop = ShellState::default();
    desktop.layout_profile.set(LayoutProfile::Wide);
    desktop
        .layout
        .open_tab(ZonePosition::Main, tab_b.clone())
        .unwrap();
    desktop
        .layout
        .open_tab(ZonePosition::Main, tab_a.clone())
        .unwrap();
    let desktop_main = main_panel(&desktop);
    assert_eq!(
        desktop.layout.panel(&desktop_main).unwrap().active,
        Some(tab_a.clone())
    );

    // 共有状態にはアクティブタブを含めないため、Webは先頭タブを選ぶ。
    let mut web = ShellState::default();
    web.layout_profile.set(LayoutProfile::Wide);
    apply_view_state(
        capture_view_state(&desktop).for_shared_workbench(),
        &mut web,
        &documents,
        &registry,
    );
    assert_eq!(
        web.layout.panel(&main_panel(&web)).unwrap().active,
        Some(tab_b.clone())
    );
    assert_eq!(
        desktop.layout.panel(&desktop_main).unwrap().active,
        Some(tab_a.clone())
    );

    // Webの選択を同期してもDesktopの選択は変わらない。
    apply_view_state(
        capture_view_state(&web).for_shared_workbench(),
        &mut desktop,
        &documents,
        &registry,
    );
    assert_eq!(
        desktop.layout.panel(&main_panel(&desktop)).unwrap().active,
        Some(tab_a)
    );
    assert_eq!(
        web.layout.panel(&main_panel(&web)).unwrap().active,
        Some(tab_b.clone())
    );

    // Desktopの選択を同期してもWebの選択は変わらない。
    apply_view_state(
        capture_view_state(&desktop).for_shared_workbench(),
        &mut web,
        &documents,
        &registry,
    );
    assert_eq!(
        web.layout.panel(&main_panel(&web)).unwrap().active,
        Some(tab_b)
    );
}
