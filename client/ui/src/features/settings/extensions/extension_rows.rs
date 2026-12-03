use super::super::*;
use gpui::Focusable;

impl SettingsFeature {
    pub(in crate::features::settings) fn extension_rows(&self) -> Vec<ExtensionRow> {
        let Some(snapshot) = self
            .extension
            .as_ref()
            .and_then(|session| session.snapshot())
        else {
            return Vec::new();
        };
        let locale = self.values.locale();
        snapshot
            .contributions()
            .iter()
            .flat_map(|contribution| {
                contribution
                    .declaration
                    .settings
                    .iter()
                    .map(|setting| {
                        let resolve = |id: &str| {
                            snapshot.resolve_text(
                                &contribution.extension_id,
                                &locale,
                                &protocol_types::localization::MessageId::new(id),
                            )
                        };
                        (
                            format!(
                                "extensions/{}/{}",
                                contribution.extension_id, setting.definition.name
                            ),
                            resolve(&setting.label),
                            setting
                                .description
                                .as_deref()
                                .map(resolve)
                                .unwrap_or_default(),
                            setting.definition.clone(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    pub(in crate::features::settings) fn save_extension(
        &mut self,
        key: String,
        value: Option<SettingValue>,
        cx: &mut Context<Self>,
    ) {
        let Some(session) = &self.extension else {
            return;
        };
        let Some(definition) = self
            .extension_rows()
            .into_iter()
            .find(|row| row.0 == key)
            .map(|row| row.3)
        else {
            return;
        };
        let Some(values) = session.resolved() else {
            return;
        };
        let Some(scope) = values.context().scopes().into_iter().rev().find(|scope| {
            definition.allows_scope(scope) && !matches!(scope, SettingsScope::ProjectShared { .. })
        }) else {
            self.message = self.t("settings.extensions.no-scope");
            cx.notify();
            return;
        };
        let Some(worker) = &self.extension_worker else {
            return;
        };
        let generation = self.extension_generation;
        if let Err(error) = worker.submit(
            cx,
            move |session| {
                session
                    .update(scope, &[(key.as_str(), value)])
                    .map_err(|e| e.to_string())
            },
            move |this, result, cx| {
                if this.extension_generation != generation {
                    return;
                }
                this.message = result.err().unwrap_or_default();
                cx.notify();
            },
        ) {
            self.message = error;
            cx.notify();
        }
    }

    pub(super) fn edit_extension(
        &mut self,
        key: String,
        kind: protocol_types::settings::ValueKind,
        value: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let input = cx.new(|cx| crate::components::SearchInput::new("", cx));
        input.update(cx, |input, cx| input.set_text(value.clone(), cx));
        crate::gpui_compat::focus(window, &input.read(cx).focus_handle(cx), cx);
        let subscription = cx.subscribe(&input, |this, _, event, cx| {
            let crate::components::SearchInputEvent::Changed(text) = event;
            if let Some(edit) = &mut this.extension_edit {
                edit.draft = text.clone();
            }
            cx.notify();
        });
        self.extension_edit = Some(ExtensionTextEdit {
            key,
            kind,
            input,
            draft: value,
            _subscription: subscription,
        });
        cx.notify();
    }

    pub(super) fn commit_extension_edit(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self.extension_edit.take() else {
            return;
        };
        let value = match edit.kind {
            protocol_types::settings::ValueKind::Text => Some(SettingValue::text(edit.draft)),
            protocol_types::settings::ValueKind::Integer => match edit.draft.parse::<i64>() {
                Ok(value) => Some(SettingValue::integer(value)),
                Err(_) => {
                    self.message = self.t("settings.extensions.invalid-integer");
                    self.extension_edit = Some(edit);
                    cx.notify();
                    return;
                }
            },
            protocol_types::settings::ValueKind::Flag => return,
        };
        self.save_extension(edit.key, value, cx);
    }
}
