//! パネル内メニュー宣言を共通の `Menu` へ変換する。

use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    ClickEvent, Context, InteractiveElement, IntoElement, SharedString, StatefulInteractiveElement,
    Window,
};
use protocol_types::extension_ui::{CommandId, MenuContext, MessageId, PanelMenu};

use super::super::{IconName, MenuEntry, MenuItemSpec};

/// 宣言からメニュー行を作る。表示条件を満たさない項目は含めない。
///
/// `on_command` は行のクリック時にコマンド ID とともに呼ばれる。機能側は
/// ここでコマンドを実行し、メニューを閉じる。
pub fn panel_menu_entries<T: 'static>(
    menu: &PanelMenu,
    context: &MenuContext,
    resolve_label: impl Fn(&MessageId) -> SharedString,
    on_command: impl Fn(&mut T, CommandId, &mut Window, &mut Context<T>) + 'static,
    cx: &mut Context<T>,
) -> Vec<MenuEntry> {
    let on_command = Rc::new(on_command);
    menu.visible_items(context)
        .into_iter()
        .map(|item| {
            let enabled = item.command.is_some() && item.enabled.matches(context);
            let command = item.command.clone();
            let key = item.id.clone();
            let spec = MenuItemSpec {
                id: SharedString::new(item.id.as_str()),
                label: resolve_label(&item.label),
                shortcut: item.shortcut_hint.clone().map(SharedString::new),
                icon: item
                    .icon
                    .as_ref()
                    .map(|icon| IconName::for_tool(icon.as_str())),
                enabled,
                selected: enabled && item.selected,
                indent: item.indent as usize,
                tree: None,
                submenu: false,
                separator_before: item.separator_before,
            };
            let handler = on_command.clone();
            MenuEntry::new(spec, cx, |row| {
                row.debug_selector(move || key.clone())
                    .when_some(command.filter(|_| enabled), |row, command| {
                        row.on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                            handler(this, command.clone(), window, cx);
                        }))
                    })
                    .into_any_element()
            })
        })
        .collect()
}
