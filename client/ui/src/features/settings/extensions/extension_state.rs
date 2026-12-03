use super::super::*;

impl SettingsFeature {
    #[cfg(not(target_family = "wasm"))]
    pub(in crate::features::settings) fn set_extension_enabled(
        &mut self,
        id: String,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        if self.extension_management_busy {
            return;
        }
        let Some(workspace) = self
            .workspace_id
            .as_ref()
            .map(protocol_types::editor_core::WorkspaceId::new)
        else {
            self.message = self.t("settings.extensions.workspace-required");
            cx.notify();
            return;
        };
        let Some(worker) = &self.extension_manager else {
            self.message = self.t("settings.extensions.read-only");
            cx.notify();
            return;
        };
        self.extension_management_busy = true;
        let generation = self.extension_generation;
        let issued_workspace = self.workspace_id.clone();
        if let Err(error) = worker.submit(
            cx,
            move |manager| manager(workspace, id, enabled),
            move |this, result, cx| {
                if this.extension_generation != generation || this.workspace_id != issued_workspace
                {
                    this.extension_management_busy = false;
                    cx.notify();
                    return;
                }
                this.extension_management_busy = false;
                this.message = result
                    .err()
                    .unwrap_or_else(|| this.t("settings.extensions.saved"));
                cx.notify();
            },
        ) {
            self.extension_management_busy = false;
            self.message = error;
        }
        cx.notify();
    }

    #[cfg(target_family = "wasm")]
    pub(in crate::features::settings) fn set_extension_enabled(
        &mut self,
        id: String,
        enabled: bool,
        cx: &mut Context<Self>,
    ) {
        if self.extension_management_busy {
            return;
        }
        if !client_state::web_host::can_manage_extensions() {
            self.message = self.t("settings.extensions.read-only");
            cx.notify();
            return;
        }
        self.extension_management_busy = true;
        let generation = self.extension_generation;
        cx.spawn(async move |this, cx| {
            let result = client_state::web_host::set_extension_enabled(id, enabled).await;
            let _ = this.update(cx, |this, cx| {
                if this.extension_generation != generation {
                    return;
                }
                this.extension_management_busy = false;
                this.message = result
                    .err()
                    .unwrap_or_else(|| this.t("settings.extensions.saved"));
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    /// 接続単位の宣言を設定画面に反映する。古い接続の通知は無視する。
    pub(crate) fn set_extension_contributions(
        &mut self,
        session: Option<client_state::ExtensionContributionSession>,
        cx: &mut Context<Self>,
    ) {
        self.extension_generation = self.extension_generation.wrapping_add(1);
        let generation = self.extension_generation;
        self.extension_edit = None;
        self.extension_management_busy = false;
        self.capability_generation = self.capability_generation.wrapping_add(1);
        self.capability_busy = false;
        self.capability_info = None;
        self.extension_worker = session.clone().map(ClientWorker::new);
        self.extension = session;
        self.refresh_extension_locales(cx);
        if let Some(session) = &self.extension {
            let receiver = session.subscribe();
            cx.spawn(async move |this, cx| {
                loop {
                    // Web には blocking receiver を待つ thread がない。
                    crate::timer::Timer::after(std::time::Duration::from_millis(200)).await;
                    let mut changed = false;
                    while receiver.try_recv().is_ok() {
                        changed = true;
                    }
                    let alive = this
                        .update(cx, |this, cx| {
                            if this.extension_generation != generation {
                                return false;
                            }
                            if changed {
                                let snapshot = this
                                    .extension
                                    .as_ref()
                                    .and_then(|session| session.snapshot());
                                if this.capability_info.as_ref().is_some_and(|info| {
                                    !snapshot.as_ref().is_some_and(|snapshot| {
                                        snapshot
                                            .extensions()
                                            .iter()
                                            .any(|entry| entry.id == info.id && entry.installed)
                                    })
                                }) || snapshot.is_none()
                                {
                                    this.capability_generation =
                                        this.capability_generation.wrapping_add(1);
                                    this.capability_busy = false;
                                    this.capability_info = None;
                                }
                                this.refresh_extension_locales(cx);
                            }
                            true
                        })
                        .unwrap_or(false);
                    if !alive {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.notify();
    }

    pub(in crate::features::settings) fn refresh_extension_locales(
        &mut self,
        cx: &mut Context<Self>,
    ) {
        let snapshot = self
            .extension
            .as_ref()
            .and_then(|session| session.snapshot());
        let packs = snapshot
            .as_ref()
            .map(|snapshot| snapshot.core_locales())
            .unwrap_or_default();
        if let Err(error) = self.locale.replace_external(packs) {
            tracing::warn!("拡張の言語を反映できません: {error:?}");
        }
        self.locale.set_active(&self.values.locale());
        let placeholder = self.t("settings.search.placeholder");
        self.search
            .update(cx, |search, cx| search.set_placeholder(placeholder, cx));
        cx.notify();
    }
}
