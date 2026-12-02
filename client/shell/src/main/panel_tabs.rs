use super::*;

/// アイコンのみ表示でもタブ名を確認できるようにするホバー表示。
struct TabLabelTooltip {
    label: String,
}

impl Render for TabLabelTooltip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        ui_kit::components::floating_panel("tab-label-tooltip", SurfaceVariant::Popover, cx)
            .px_2()
            .py_1()
            .text_size(tokens::typography::FONT_SM)
            .child(self.label.clone())
    }
}

impl Shell {
    pub(super) fn tab_title(&self, position: ZonePosition, tab: &PanelTab) -> String {
        match tab {
            PanelTab::Tool { view, .. } => self
                .feature_registry
                .zone_contributions(position)
                .into_iter()
                .find(|contribution| contribution.view.as_ref() == Some(view))
                .map(|contribution| self.contribution_title(contribution))
                .unwrap_or_else(|| view.as_str().to_owned()),
            PanelTab::Document(document_id) => self
                .session
                .tabs()
                .into_iter()
                .find(|document| document.id == *document_id)
                .map(|document| document.display_name)
                .unwrap_or_else(|| "Document".to_owned()),
        }
    }
    /// Renders scrollable tabs with selection, close, context menu, and drag handlers.
    /// Detached windows omit the tool-add button.
    pub(super) fn render_tool_panel_header(
        &self,
        position: ZonePosition,
        panel: &PanelHost,
        panel_id: &PanelId,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let is_panel_focused = self.shell.focused_panel.as_ref() == Some(panel_id);
        let sidebar_surface = match position {
            ZonePosition::Left => Some(types::extension_ui::ChromeSurface::LeftBar),
            ZonePosition::Right => Some(types::extension_ui::ChromeSurface::RightBar),
            ZonePosition::Bottom | ZonePosition::Main => None,
        };
        // 2 列表示は左右サイドバーだけ。固定幅 24px のアイコンを 2 列に並べる。
        // 高さが際限なく伸びないよう、上限行数を超えるときは 1 列の横スクロールへ戻す。
        let visible_tabs = panel
            .tabs
            .iter()
            .filter(|tab| self.shell.view_visible(tab))
            .count();
        let grid_items = visible_tabs + usize::from(!self.detached);
        let two_columns = sidebar_surface.is_some()
            && self.shell.chrome.sidebar_columns() == types::extension_ui::SidebarColumns::Two
            && visible_tabs > 0
            && grid_items.div_ceil(2) <= MAX_SIDEBAR_GRID_ROWS;
        // 同じ Zone の分割パネルでバー項目を重複して描画しない。
        let show_sidebar_chrome = sidebar_surface.is_some()
            && self.shell.layout.first_panel_in_zone(position).as_ref() == Some(panel_id);
        let scroll_state = self.scroll_states.panel_tabs(panel_id);
        let max_offset = ui_kit::gpui_compat::max_offset(&scroll_state.handle());
        let offset = scroll_state.handle().offset();
        let has_overflow = max_offset.width > px(0.0);
        let show_right_gradient = has_overflow && -offset.x < max_offset.width - px(1.0);
        let show_left_gradient = has_overflow && -offset.x > px(1.0);

        let mut tab_items: Vec<gpui::AnyElement> = panel
            .tabs
            .iter()
            .filter(|tab| self.shell.view_visible(tab))
            .enumerate()
            .map(|(index, tab)| {
                let label = self.tab_title(position, tab);
                let active = self.shell.visible_active(panel) == Some(tab);
                let file_icon = match tab {
                    PanelTab::Document(document_id) => self
                        .session
                        .tabs()
                        .into_iter()
                        .find(|document| document.id == *document_id)
                        .map(|document| {
                            crate::file_display::display_info(
                                document
                                    .path
                                    .as_deref()
                                    .unwrap_or_else(|| std::path::Path::new("")),
                                FileEntryKind::File,
                                &self.languages,
                            )
                            .icon
                        }),
                    PanelTab::Tool { .. } => None,
                };
                let tool_icon = tab.view_id().and_then(|view| {
                    self.feature_registry
                        .zone_contributions(position)
                        .into_iter()
                        .find(|contribution| contribution.view.as_ref() == Some(view))
                        .map(|contribution| IconName::for_tool(contribution.icon.as_str()))
                });
                let tab_display = self.shell.chrome.tab_display();
                let has_icon = file_icon.is_some() || tool_icon.is_some();
                let show_icon = if two_columns {
                    true
                } else {
                    tab_display.shows_icon()
                };
                let show_label = if two_columns {
                    !has_icon
                } else {
                    tab_display.shows_label(sidebar_surface.is_some()) || !has_icon
                };
                let file_icon = show_icon.then_some(file_icon).flatten();
                let tool_icon = show_icon.then_some(tool_icon).flatten();
                let tooltip_label = label.clone();
                let tab = tab.clone();
                let close_tab = tab.clone();
                let context_tab = tab.clone();
                let context_panel = panel_id.clone();
                let pinned = panel.pinned.contains(&tab);
                let debug_id = format!("panel-tab-{}-{index}", panel_id.as_str());
                let select_panel = panel_id.clone();
                let close_panel_id = panel_id.clone();
                let drag_shell = cx.entity().downgrade();
                let drag_label = label.clone();
                let measured = std::rc::Rc::new(std::cell::Cell::new(None::<gpui::Bounds<Pixels>>));
                let measure_bounds = measured.clone();
                let tab_bounds = self.tab_bounds.clone();
                let measured_tab = tab.clone();
                let drag = DraggedPanelTab {
                    group: self.group,
                    source_host: self.host,
                    source_panel: panel_id.clone(),
                    tab: tab.clone(),
                };

                let (bg_color, border_color, text_color) = if active && is_panel_focused {
                    (
                        theme::colors(cx).button_background_focused,
                        theme::colors(cx).button_border_focused,
                        theme::colors(cx).text_primary,
                    )
                } else if active {
                    (
                        theme::colors(cx).button_background_selected,
                        theme::colors(cx).button_border_selected,
                        theme::colors(cx).text_primary,
                    )
                } else {
                    (
                        theme::colors(cx).button_background,
                        gpui::rgba(0x00000000),
                        theme::colors(cx).text_secondary,
                    )
                };

                div()
                    .id(ElementId::Name(
                        format!("panel-tab-{}-{index}", panel_id.as_str()).into(),
                    ))
                    .debug_selector(move || debug_id.clone())
                    .h(px(if two_columns { 22.0 } else { 26.0 }))
                    .when(two_columns, |tab_el| tab_el.w(px(24.0)).justify_center())
                    .relative()
                    .child(
                        gpui::canvas(
                            move |bounds, _, _| {
                                measure_bounds.set(Some(bounds));
                                tab_bounds.borrow_mut().insert(measured_tab.clone(), bounds);
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .px(px(4.0))
                    .gap(px(3.0))
                    .rounded(tokens::radius::CONTROL)
                    .border_1()
                    .border_color(border_color)
                    .bg(bg_color)
                    .flex()
                    .items_center()
                    .text_size(tokens::typography::FONT_SM)
                    .text_color(text_color)
                    .hover(|style| {
                        if !active {
                            style
                                .bg(theme::colors(cx).button_background_hover)
                                .text_color(theme::colors(cx).text_primary)
                        } else {
                            style
                        }
                    })
                    .cursor(CursorStyle::PointingHand)
                    .on_drag(drag, move |drag: &DraggedPanelTab, offset, window, cx| {
                        let size = measured
                            .get()
                            .map(|bounds| bounds.size)
                            .unwrap_or(gpui::size(px(160.), px(26.)));
                        let preview = crate::drag_preview::open(
                            &drag_label,
                            file_icon,
                            pinned,
                            size,
                            window.mouse_position(),
                            window,
                            cx,
                        );
                        let _ = drag_shell.update(cx, |shell, _| {
                            shell.drop_target = None;
                            shell.tab_drag.begin(drag.clone());
                            shell.drag_preview = preview;
                        });
                        cx.new(|_| {
                            crate::drag_preview::DragPreview::new(
                                drag_label.clone(),
                                file_icon,
                                pinned,
                                size,
                                point(offset.x - size.width / 2., offset.y - size.height / 2.),
                                !cfg!(target_os = "windows"),
                            )
                        })
                    })
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            if this.tab_mutations_blocked {
                                return;
                            }
                            this.tab_context =
                                Some((context_panel.clone(), context_tab.clone(), event.position));
                            ui_kit::gpui_compat::focus(window, &this.focus_handle, cx);
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| match tab.clone() {
                        PanelTab::Tool { view, .. } => {
                            this.select_tab_in_panel(
                                select_panel.clone(),
                                position,
                                tab.clone(),
                                cx,
                            );
                            // 外部 Resource を参照するタブは、その Resource を操作対象にする。
                            if let Some(resource) = tab.resource() {
                                cx.emit(UiCommand::ActivateViewResource {
                                    view,
                                    resource: resource.to_owned(),
                                });
                            }
                        }
                        PanelTab::Document(document_id) => {
                            this.select_tab_in_panel(
                                select_panel.clone(),
                                position,
                                PanelTab::Document(document_id.clone()),
                                cx,
                            );
                            cx.emit(UiCommand::ActivateDocument(document_id));
                            let _ = window;
                        }
                    }))
                    .when_some(file_icon, |tab_el, icon| {
                        tab_el.child(ui_kit::components::FileIcon::new(icon).size(px(12.0)))
                    })
                    .when_some(tool_icon, |tab_el, icon| {
                        tab_el.child(ui_kit::components::Icon::new(icon).size(px(12.0)))
                    })
                    .when(!show_label, |tab_el| {
                        tab_el.tooltip(move |_, cx| {
                            cx.new(|_| TabLabelTooltip {
                                label: tooltip_label.clone(),
                            })
                            .into()
                        })
                    })
                    .when(show_label, |tab_el| tab_el.child(label))
                    .when(!pinned && !two_columns, |element| {
                        element.child(
                            div()
                                .id(ElementId::Name(
                                    format!("close-tab-{}-{index}", panel_id.as_str()).into(),
                                ))
                                .size(px(11.0))
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(theme::colors(cx).text_secondary)
                                .cursor(CursorStyle::PointingHand)
                                .hover(|style| style.text_color(theme::colors(cx).text_primary))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|_, _, _, cx| {
                                        cx.stop_propagation();
                                    }),
                                )
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.close_tab_in_panel(
                                        close_panel_id.clone(),
                                        position,
                                        close_tab.clone(),
                                        window,
                                        cx,
                                    );
                                }))
                                .child(Icon::new(IconName::X).size(px(9.0))),
                        )
                    })
                    .into_any_element()
            })
            .collect();

        if !has_overflow && !self.detached && !two_columns {
            tab_items.push(add_tool_button(panel_id, "inline", cx).into_any_element());
        }

        let mut grid_rows = 0;
        let tab_container = if two_columns {
            if !self.detached {
                tab_items.push(
                    add_tool_button(panel_id, "grid", cx)
                        .h(px(22.0))
                        .into_any_element(),
                );
            }
            // 1 列目へ上から詰め、あふれた分を 2 列目へ置く（列優先）。
            let rows = tab_items.len().div_ceil(2);
            grid_rows = rows;
            let mut columns = [Vec::new(), Vec::new()];
            for (index, item) in tab_items.into_iter().enumerate() {
                let column = usize::from(index >= rows);
                columns[column].push(item);
            }
            let mut grid = div()
                .w(px(50.0))
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_start()
                .gap(px(2.0));
            for column in columns {
                grid = grid.child(
                    div()
                        .w(px(24.0))
                        .flex()
                        .flex_col()
                        .items_center()
                        .gap(px(2.0))
                        .children(column),
                );
            }
            div().flex_shrink_0().child(grid)
        } else {
            let mut container = div()
                .relative()
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .flex()
                .items_center()
                .child(
                    scroll_viewport(
                        ElementId::Name(format!("panel-tabs-{}", panel_id.as_str()).into()),
                        ScrollAxis::Horizontal,
                        &scroll_state,
                        div()
                            .flex()
                            .items_center()
                            .gap(tokens::spacing::XS)
                            .children(tab_items),
                        cx,
                    )
                    .flex_1()
                    .min_w(px(0.0)),
                );

            if show_left_gradient {
                container =
                    container.child(div().absolute().top_0().bottom_0().left_0().w(px(20.0)).bg(
                        gpui::linear_gradient(
                            270.0,
                            gpui::linear_color_stop(gpui::rgba(0x00000000), 0.0),
                            gpui::linear_color_stop(theme::colors(cx).background_secondary, 1.0),
                        ),
                    ));
            }

            if show_right_gradient {
                container = container.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .right_0()
                        .w(px(20.0))
                        .bg(gpui::linear_gradient(
                            90.0,
                            gpui::linear_color_stop(gpui::rgba(0x00000000), 0.0),
                            gpui::linear_color_stop(theme::colors(cx).background_secondary, 1.0),
                        )),
                );
            }
            container
        };

        let header_debug = match position {
            ZonePosition::Left => "panel-header-left",
            ZonePosition::Right => "panel-header-right",
            ZonePosition::Bottom => "panel-header-bottom",
            ZonePosition::Main => "panel-header-main",
        };
        let mut header =
            ui_kit::components::panel_header().debug_selector(move || header_debug.into());
        if two_columns {
            let rows = grid_rows.max(1) as f32;
            header = header.h(px(rows * 22.0 + (rows - 1.0) * 2.0 + 6.0));
        }
        if show_sidebar_chrome && let Some(surface) = sidebar_surface {
            header = header.child(self.render_chrome_region(
                surface,
                types::extension_ui::ChromeRegion::Start,
                cx,
            ));
            header = header.child(self.render_chrome_region(
                surface,
                types::extension_ui::ChromeRegion::Center,
                cx,
            ));
        }
        header = header.child(tab_container);
        if show_sidebar_chrome && let Some(surface) = sidebar_surface {
            header = header.child(self.render_chrome_region(
                surface,
                types::extension_ui::ChromeRegion::End,
                cx,
            ));
        }
        if let Some(surface) = sidebar_surface {
            header = header.on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, _, _, cx| {
                    this.open_chrome_customizer(surface, cx);
                }),
            );
        }
        header.when(has_overflow && !self.detached && !two_columns, |bar| {
            bar.child(add_tool_button(panel_id, "fixed", cx))
        })
    }
}

/// 左右サイドバーの 2 列グリッドで許す最大行数。超えるときは 1 列へ戻す。
const MAX_SIDEBAR_GRID_ROWS: usize = 4;

/// タブ列へ足す「ツールを開く」ボタン。`cx` の借用を保持しないよう関数へ切り出す。
fn add_tool_button(
    panel_id: &PanelId,
    id_suffix: &'static str,
    cx: &mut Context<Shell>,
) -> gpui::Stateful<gpui::Div> {
    let target = panel_id.clone();
    div()
        .id(ElementId::Name(
            format!("open-tool-{}-{id_suffix}", panel_id.as_str()).into(),
        ))
        .flex_shrink_0()
        .size(px(24.0))
        .rounded(tokens::radius::CONTROL)
        .flex()
        .items_center()
        .justify_center()
        .text_color(theme::colors(cx).text_secondary)
        .cursor(CursorStyle::PointingHand)
        .hover(|style| {
            style
                .bg(theme::colors(cx).button_background_hover)
                .text_color(theme::colors(cx).text_primary)
        })
        .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
            this.open_tool_picker(target.clone(), event.position(), window, cx);
        }))
        .child("+")
}
