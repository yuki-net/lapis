use super::super::*;

impl SettingsFeature {
    pub(in crate::features::settings) fn render_extensions_page(
        &self,
        cx: &mut Context<Self>,
    ) -> gpui::Div {
        let resolved = self
            .extension
            .as_ref()
            .and_then(|session| session.resolved());
        let rows = self
            .extension_rows()
            .into_iter()
            .filter(|row| self.matches_search(&[row.0.clone(), row.1.clone(), row.2.clone()]))
            .map(|(key, label, description, definition)| {
                let current = resolved
                    .as_ref()
                    .and_then(|values| values.extension_setting(&key))
                    .and_then(|value| value.value())
                    .cloned();
                let mut options = definition.allowed_values.clone();
                if options.is_none()
                    && definition.value_kind == protocol_types::settings::ValueKind::Flag
                {
                    options = Some(vec![SettingValue::flag(false), SettingValue::flag(true)]);
                }
                let control = if let Some(options) = options {
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_1()
                        .children(options.into_iter().enumerate().map(|(index, value)| {
                            let selected = current.as_ref() == Some(&value);
                            let text = extension_value_text(&value);
                            let key = key.clone();
                            div()
                                .id(gpui::SharedString::from(format!("extension-{key}-{index}")))
                                .px_3()
                                .py_2()
                                .rounded(px(4.0))
                                .bg(if selected {
                                    theme::colors(cx).button_background_selected
                                } else {
                                    theme::colors(cx).background_secondary
                                })
                                .text_size(px(12.0))
                                .text_color(theme::colors(cx).text_primary)
                                .child(text)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.save_extension(key.clone(), Some(value.clone()), cx)
                                }))
                        }))
                        .into_any_element()
                } else {
                    let value = current
                        .as_ref()
                        .map(extension_value_text)
                        .unwrap_or_default();
                    let display = if value.is_empty() {
                        self.t("settings.value.unset")
                    } else {
                        value.clone()
                    };
                    let key = key.clone();
                    let kind = definition.value_kind;
                    div()
                        .id(gpui::SharedString::from(format!("extension-edit-{key}")))
                        .px_3()
                        .py_2()
                        .rounded(px(4.0))
                        .bg(theme::colors(cx).background_secondary)
                        .text_size(px(12.0))
                        .text_color(theme::colors(cx).text_primary)
                        .child(display)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.edit_extension(key.clone(), kind, value.clone(), window, cx)
                        }))
                        .into_any_element()
                };
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_size(px(13.0))
                            .text_color(theme::colors(cx).text_primary)
                            .child(label),
                    )
                    .when(!description.is_empty(), |row| {
                        row.child(
                            div()
                                .text_size(px(11.0))
                                .text_color(theme::colors(cx).text_tertiary)
                                .child(description),
                        )
                    })
                    .child(
                        div().flex().items_center().gap_2().child(control).child(
                            div()
                                .id(gpui::SharedString::from(format!("extension-reset-{key}")))
                                .px_3()
                                .py_2()
                                .text_size(px(12.0))
                                .text_color(theme::colors(cx).text_tertiary)
                                .child(self.t("settings.extensions.reset"))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.save_extension(key.clone(), None, cx)
                                })),
                        ),
                    )
            })
            .collect::<Vec<_>>();
        let mut page = div()
            .w_full()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .text_size(px(16.0))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(theme::colors(cx).text_primary)
                    .child(self.t("settings.extensions.title")),
            )
            .child(
                div()
                    .p_4()
                    .rounded(px(8.0))
                    .bg(theme::colors(cx).background_tertiary)
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(
                        self.extension
                            .as_ref()
                            .and_then(|session| session.snapshot())
                            .into_iter()
                            .flat_map(|snapshot| snapshot.extensions().to_vec())
                            .filter(|entry| {
                                let mut haystack = vec![
                                    entry.id.clone(),
                                    entry.version.clone(),
                                    self.t("settings.extensions.title"),
                                ];
                                if Self::bundled_badge_shown(entry) {
                                    haystack.push(self.t("settings.extensions.bundled"));
                                }
                                self.matches_search(&haystack)
                            })
                            .map(|entry| {
                                let capability_id = entry.id.clone();
                                let current = match entry.active {
                                    Some(true) => self.t("settings.extensions.active"),
                                    Some(false) => self.t("settings.extensions.inactive"),
                                    None => self.t("settings.extensions.unknown"),
                                };
                                let next = if entry.enabled {
                                    self.t("settings.extensions.next-on")
                                } else {
                                    self.t("settings.extensions.next-off")
                                };
                                let action = if Self::bundled_badge_shown(&entry) {
                                    self.render_bundled_badge(&entry.id, cx)
                                } else {
                                    self.render_extension_action(
                                        entry.id.clone(),
                                        entry.enabled,
                                        entry.installed && !entry.incompatible,
                                        cx,
                                    )
                                };
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_size(px(13.0))
                                            .text_color(theme::colors(cx).text_primary)
                                            .child(format!("{}  {}", entry.id, entry.version)),
                                    )
                                    .child(
                                        div()
                                            .text_size(px(11.0))
                                            .text_color(theme::colors(cx).text_tertiary)
                                            .child(format!("{current} · {next}")),
                                    )
                                    .child(action)
                                    .when(entry.installed && !entry.incompatible, |row| {
                                        row.child(
                                            div()
                                                .id(gpui::SharedString::from(format!(
                                                    "capabilities-{}",
                                                    capability_id
                                                )))
                                                .text_size(px(12.0))
                                                .text_color(theme::colors(cx).text_accent)
                                                .child(self.t("settings.extensions.permissions"))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.manage_capabilities(
                                                        capability_id.clone(),
                                                        None,
                                                        cx,
                                                    )
                                                })),
                                        )
                                    })
                            }),
                    ),
            )
            .child(
                div()
                    .p_4()
                    .rounded(px(8.0))
                    .bg(theme::colors(cx).background_tertiary)
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(rows),
            );
        if let Some(info) = &self.capability_info {
            let mut panel = div()
                .p_4()
                .rounded(px(8.0))
                .bg(theme::colors(cx).background_tertiary)
                .flex()
                .flex_col()
                .gap_2()
                .child(format!(
                    "{}: {}",
                    self.t("settings.extensions.permissions"),
                    info.id
                ));
            if info.capabilities.is_empty() {
                panel = panel.child(self.t("settings.extensions.permissions-empty"));
            }
            for capability in &info.capabilities {
                let description = if capability.id == "process.pty" {
                    self.t("settings.extensions.pty-description")
                } else {
                    format!("{} {}", capability.id, capability.version)
                };
                let status = if capability.approved {
                    self.t("settings.extensions.permission-granted")
                } else {
                    self.t("settings.extensions.permission-denied")
                };
                let mut row = div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(description)
                    .child(status);
                if capability.supported || capability.approved {
                    let request = client_state::HostExtensionSetCapabilityRequest {
                        id: info.id.clone(),
                        manifest_digest: info.manifest_digest.clone(),
                        capability: capability.id.clone(),
                        version: capability.version.clone(),
                        approved: !capability.approved,
                    };
                    let text = if capability.approved {
                        self.t("settings.extensions.permission-revoke")
                    } else {
                        self.t("settings.extensions.permission-approve")
                    };
                    let id = info.id.clone();
                    let button = div()
                        .id(gpui::SharedString::from(format!(
                            "capability-{}-{}",
                            id, capability.id
                        )))
                        .text_size(px(12.0))
                        .text_color(theme::colors(cx).text_accent)
                        .child(text);
                    row = row.child(button.when(!self.capability_busy, |button| {
                        button.on_click(cx.listener(move |this, _, _, cx| {
                            this.manage_capabilities(id.clone(), Some(request.clone()), cx)
                        }))
                    }));
                } else {
                    row = row.child(self.t("settings.extensions.permission-unsupported"));
                }
                panel = panel.child(row);
            }
            page = page.child(panel);
        }
        if let Some(edit) = &self.extension_edit {
            page =
                page.child(
                    div()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(edit.input.clone())
                        .child(
                            div()
                                .flex()
                                .gap_2()
                                .child(
                                    div()
                                        .id("extension-save")
                                        .px_3()
                                        .py_2()
                                        .rounded(px(4.0))
                                        .bg(theme::colors(cx).button_background_selected)
                                        .child(self.t("settings.value.save"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.commit_extension_edit(cx)
                                        })),
                                )
                                .child(
                                    div()
                                        .id("extension-cancel")
                                        .px_3()
                                        .py_2()
                                        .child(self.t("settings.value.cancel"))
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.extension_edit = None;
                                            cx.notify();
                                        })),
                                ),
                        )
                        .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, _, cx| {
                            if event.keystroke.key == "enter" {
                                cx.stop_propagation();
                                this.commit_extension_edit(cx);
                            }
                        })),
                );
        }
        page
    }
}
