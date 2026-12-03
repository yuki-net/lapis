use super::super::*;

impl SettingsFeature {
    #[cfg(not(target_family = "wasm"))]
    pub(in crate::features::settings) fn manage_capabilities(
        &mut self,
        id: String,
        action: Option<client_state::HostExtensionSetCapabilityRequest>,
        cx: &mut Context<Self>,
    ) {
        if action.is_none() {
            self.capability_info = None;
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
        let Some(worker) = &self.capability_manager else {
            self.message = self.t("settings.extensions.read-only");
            cx.notify();
            return;
        };
        self.capability_generation = self.capability_generation.wrapping_add(1);
        let generation = self.capability_generation;
        let extension_generation = self.extension_generation;
        let issued_workspace = self.workspace_id.clone();
        let requested_id = id.clone();
        self.capability_busy = true;
        if let Err(error) = worker.submit(
            cx,
            move |manager| manager(workspace, id, action),
            move |this, result, cx| {
                if this.capability_generation != generation
                    || this.extension_generation != extension_generation
                    || this.workspace_id != issued_workspace
                {
                    return;
                }
                this.capability_busy = false;
                if !this.extension_is_current(&requested_id) {
                    this.capability_info = None;
                    cx.notify();
                    return;
                }
                match result {
                    Ok(info) => {
                        this.capability_info = Some(info);
                        this.message.clear();
                    }
                    Err(error) => this.message = error,
                }
                cx.notify();
            },
        ) {
            self.capability_busy = false;
            self.message = error;
        }
        cx.notify();
    }

    #[cfg(target_family = "wasm")]
    pub(in crate::features::settings) fn manage_capabilities(
        &mut self,
        id: String,
        action: Option<client_state::HostExtensionSetCapabilityRequest>,
        cx: &mut Context<Self>,
    ) {
        if action.is_none() {
            self.capability_info = None;
        }
        if action.is_some() && !client_state::web_host::can_manage_extensions() {
            self.message = self.t("settings.extensions.read-only");
            cx.notify();
            return;
        }
        self.capability_generation = self.capability_generation.wrapping_add(1);
        let generation = self.capability_generation;
        let extension_generation = self.extension_generation;
        let requested_id = id.clone();
        self.capability_busy = true;
        cx.spawn(async move |this, cx| {
            let result = async {
                if let Some(action) = action {
                    client_state::web_host::set_extension_capability(action).await?;
                }
                client_state::web_host::extension_capabilities(id).await
            }
            .await;
            let _ = this.update(cx, |this, cx| {
                if this.capability_generation != generation
                    || this.extension_generation != extension_generation
                {
                    return;
                }
                this.capability_busy = false;
                if !this.extension_is_current(&requested_id) {
                    this.capability_info = None;
                    cx.notify();
                    return;
                }
                match result {
                    Ok(info) => {
                        this.capability_info = Some(info);
                        this.message.clear();
                    }
                    Err(error) => this.message = error,
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn extension_is_current(&self, id: &str) -> bool {
        self.extension
            .as_ref()
            .and_then(|session| session.snapshot())
            .is_some_and(|snapshot| {
                snapshot
                    .extensions()
                    .iter()
                    .any(|entry| entry.id == id && entry.installed)
            })
    }
}
