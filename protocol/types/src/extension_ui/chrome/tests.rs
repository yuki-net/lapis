use super::*;

#[test]
fn command_requires_id_label_and_icon() {
    assert!(
        CommandDeclaration::new("snowfairy.command.save", "command.save", "save", 0)
            .validate()
            .is_ok()
    );
    assert!(
        CommandDeclaration::new("", "command.save", "save", 0)
            .validate()
            .is_err()
    );
    assert!(
        CommandDeclaration::new("snowfairy.command.save", "command.save", "", 0)
            .validate()
            .is_err()
    );
}

#[test]
fn layout_defaults_keep_icons_and_clamps_bottom_height() {
    let layout: ChromeLayout = serde_json::from_str("{}").unwrap();
    assert!(layout.top_bar);
    assert!(layout.bottom_bar);
    assert_eq!(layout.tab_display, TabDisplay::Default);
    assert_eq!(layout.sidebar_columns, SidebarColumns::One);
    assert!(layout.slots.is_empty());
    let mut layout = ChromeLayout {
        bottom_bar_height: 10_000.0,
        slots: vec![
            ChromeSlotPlacement {
                id: "chrome.a".into(),
                surface: ChromeSurface::TopBar,
                region: ChromeRegion::Start,
                order: 0,
                hidden: false,
            },
            ChromeSlotPlacement {
                id: "chrome.a".into(),
                surface: ChromeSurface::BottomBar,
                region: ChromeRegion::End,
                order: 0,
                hidden: false,
            },
            ChromeSlotPlacement {
                id: "chrome.b".into(),
                surface: ChromeSurface::TopBar,
                region: ChromeRegion::Start,
                order: 1,
                hidden: false,
            },
        ],
        ..Default::default()
    }
    .normalized();
    assert_eq!(
        layout.bottom_bar_height,
        ChromeLayout::MAX_BOTTOM_BAR_HEIGHT
    );
    assert_eq!(layout.slots.len(), 2);
    assert!(!layout.toggle_top_bar());
    assert!(layout.toggle_top_bar());
    assert!(!layout.toggle_bottom_bar());
}

#[test]
fn display_modes_map_to_icon_and_label() {
    assert!(TabDisplay::Default.shows_icon());
    assert!(TabDisplay::Default.shows_label(false));
    assert!(!TabDisplay::Default.shows_label(true));
    assert!(!TabDisplay::Text.shows_icon());
    assert!(TabDisplay::Text.shows_label(false));
    assert!(TabDisplay::Text.shows_label(true));
    assert!(TabDisplay::Icon.shows_icon());
    assert!(!TabDisplay::Icon.shows_label(false));
    assert!(!TabDisplay::Icon.shows_label(true));
    assert!(TabDisplay::Both.shows_icon());
    assert!(TabDisplay::Both.shows_label(false));
    assert!(TabDisplay::Both.shows_label(true));
}

#[test]
fn old_item_declaration_with_command_migrates_to_source() {
    let declaration: ChromeItemDeclaration = serde_json::from_str(
        r#"{"id":"chrome.save","command":"snowfairy.command.save-document","surface":"top-bar","region":"start","order":1}"#,
    )
    .unwrap();
    assert_eq!(
        declaration.source,
        ChromeSlotSource::Command("snowfairy.command.save-document".into())
    );
}

#[test]
fn old_layout_with_top_items_is_read_as_legacy_order() {
    let layout: ChromeLayout = serde_json::from_str(
        r#"{"top_items":["snowfairy.command.open-quick-search","snowfairy.command.open-notifications"]}"#,
    )
    .unwrap();
    assert!(layout.slots.is_empty());
    assert_eq!(
        layout.legacy_top_items,
        [
            "snowfairy.command.open-quick-search".into(),
            "snowfairy.command.open-notifications".into()
        ]
    );
    let encoded = serde_json::to_string(&layout).unwrap();
    assert!(!encoded.contains("top_items"));
}

#[test]
fn layout_round_trips_through_json() {
    let layout = ChromeLayout {
        top_bar: false,
        bottom_bar_height: 48.0,
        tab_display: TabDisplay::Both,
        sidebar_columns: SidebarColumns::Two,
        slots: vec![ChromeSlotPlacement {
            id: "chrome.open-search".into(),
            surface: ChromeSurface::TopBar,
            region: ChromeRegion::End,
            order: 20,
            hidden: false,
        }],
        custom_shortcuts: vec![CustomShortcut {
            id: "chrome.custom.1".into(),
            label: "command.save-document".into(),
            resolved_label: None,
            command: "snowfairy.command.save-document".into(),
            icon: "save".into(),
        }],
        ..Default::default()
    };
    let encoded = serde_json::to_string(&layout).unwrap();
    assert_eq!(
        serde_json::from_str::<ChromeLayout>(&encoded).unwrap(),
        layout
    );
}
