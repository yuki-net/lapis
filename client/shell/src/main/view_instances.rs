//! 宣言された View の個体を Layout と一致させる Shell 側の処理。
//!
//! View の種類ごとの分岐はここに置かない。個体を所有する機能は
//! [`crate::extension_ui::ViewLifecycle`] を実装してレジストリへ登録し、
//! Shell は「Layout 上にタブがある／ない」と「表示中か」だけを見て、
//! 生成・表示の反映・終了を機能へ委ねる。機能からの要求（タブ追加・
//! Resource 差し替え）は要求として受け取り、Layout への適用だけを行う。

use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::extension_ui::{ViewLifecycle, ViewNotifier, ViewRequest};

/// タブの表示状態を1つの View について解決した結果。
struct TabState {
    view: ViewId,
    instance: ViewInstanceId,
    resource: Option<String>,
    visible: bool,
}

impl Shell {
    ///
    /// 提供元 ID は宣言の識別と有効状態の更新にだけ使う。描画器は
    /// `content_type` で共有するため、別リポジトリの拡張が同じ種別を宣言しても
    /// 同じ native 描画器へ接続できる。
    pub fn sync_extension_declarations(
        &mut self,
        declarations: impl IntoIterator<
            Item = (
                String,
                Vec<(
                    protocol_types::extension_ui::ContributedView,
                    protocol_types::extension_ui::UiContribution,
                )>,
            ),
        >,
        cx: &mut Context<Self>,
    ) -> Result<(), crate::extension_ui::FeatureRegistrationError> {
        let declarations = declarations.into_iter().collect::<Vec<_>>();
        let removed = self
            .feature_registry
            .sync_providers(declarations.iter().cloned())?;
        for (_, views) in &declarations {
            for (view, _) in views {
                let id = ViewId::new(view.id.clone());
                self.feature_registry.set_view_presentation(
                    &id,
                    match view.default_zone {
                        protocol_types::extension_ui::ContributedZone::Main => ZonePosition::Main,
                        protocol_types::extension_ui::ContributedZone::Left => ZonePosition::Left,
                        protocol_types::extension_ui::ContributedZone::Bottom => {
                            ZonePosition::Bottom
                        }
                        protocol_types::extension_ui::ContributedZone::Right => ZonePosition::Right,
                    },
                    view.multiple_instances,
                    view.open_command.clone().map(Into::into),
                );
                self.shell.hidden_view_types.remove(&id);
            }
        }
        for view in removed {
            self.shell.hidden_view_types.insert(view);
        }
        let views = self
            .feature_registry
            .provider_view_ids()
            .collect::<Vec<_>>();
        for view in views {
            if self.feature_registry.declaration(view).is_some()
                && self.feature_registry.lifecycle(view).is_some()
            {
                self.shell.unregistered_view_types.remove(view);
            }
        }
        self.synchronize_view_instances(cx);
        self.refresh_feature_activation(cx);
        cx.notify();
        Ok(())
    }

    /// 稼働中拡張のパネル外宣言を、組み込み宣言と同じレジストリへ反映する。
    ///
    /// 不正な宣言は現在の表示を保ったまま拒否する。停止した拡張の項目は
    /// `replace_extensions` が builtin + 現行分で作り直すため残らない。
    pub fn sync_extension_chrome<'a>(
        &mut self,
        declarations: impl IntoIterator<
            Item = (&'a str, &'a protocol_types::extension_ui::StaticChrome),
        >,
        cx: &mut Context<Self>,
    ) {
        if let Err(error) = self
            .shell
            .chrome_declarations
            .replace_extensions(declarations)
        {
            tracing::warn!(target: "snowfairy::extensions", "パネル外宣言を登録できませんでした: {error}");
            return;
        }
        cx.notify();
    }

    /// 目録と実際に稼働中の拡張から、公開する View を更新する。
    pub fn sync_extension_availability(
        &mut self,
        live: impl IntoIterator<Item = String>,
        catalog: impl IntoIterator<Item = String>,
        cx: &mut Context<Self>,
    ) {
        for view in self
            .feature_registry
            .sync_provider_availability(live, catalog)
        {
            self.shell.hidden_view_types.insert(view);
        }
        self.synchronize_view_instances(cx);
        self.refresh_feature_activation(cx);
        cx.notify();
    }

    /// クライアント native 描画器をコンテンツ種別で登録する。
    pub fn register_content_renderer(
        &mut self,
        content_type: &str,
        renderer: Rc<RefCell<dyn ViewLifecycle>>,
        cx: &mut Context<Self>,
    ) {
        self.feature_registry
            .register_content_renderer(content_type, renderer.clone());
        let views = self
            .feature_registry
            .connect_renderer(content_type, renderer);
        for view in views {
            self.shell.unregistered_view_types.remove(&view);
        }
        self.synchronize_view_instances(cx);
        cx.notify();
    }

    /// 個体を所有する機能をレジストリへ登録し、タブとの配線を始める。
    ///
    /// Window ごとに1回だけ呼ぶ。以降のタブの生成・表示・終了は、登録した
    /// 機能が自分の個体に対して行う。機能固有の操作（コンテキスト切替・
    /// 永続化）は呼び出し側が受け取ったハンドルから行う。
    pub fn configure_view_lifecycles(
        &mut self,
        lifecycle: Rc<RefCell<dyn ViewLifecycle>>,
        view: ViewId,
        cx: &mut Context<Self>,
    ) {
        self.feature_registry
            .register_view_lifecycle(view.clone(), lifecycle);
        if self.feature_registry.declaration(&view).is_some() {
            self.shell.unregistered_view_types.remove(&view);
        }
        // 機能の外部変更通知を、Shell の再同期へ繋ぐ。変更は画面全体ではなく
        // 該当 View の個体だけに配る。
        let shell = cx.entity().downgrade();
        let notify: ViewNotifier = Rc::new(move |cx: &mut App| {
            shell
                .update(cx, |shell, cx| {
                    shell.feature_registry.changed(cx);
                    shell.synchronize_view_instances(cx);
                    cx.notify();
                })
                .is_ok()
        });
        self.feature_registry.ensure_started(&view, notify, cx);
        self.synchronize_view_instances(cx);
    }

    /// タブの表示状態を各機能へ伝え、機能からの要求を Layout に適用する。
    ///
    /// 機能の登録は View の種類に依存しない。以後に個体所有者を増やす場合も
    /// 同じ経路を使う。
    pub fn synchronize_owned_instances(&mut self, cx: &mut Context<Self>) {
        let states = self.tab_states();
        let views = self
            .feature_registry
            .lifecycle_views()
            .into_iter()
            .collect::<Vec<_>>();
        for view in views {
            let owned = states.iter().filter(|state| state.view == view);
            let wanted = owned
                .clone()
                .map(|state| state.instance.clone())
                .collect::<Vec<_>>();
            // タブがあるのに実体が無ければ、個体所有者に作らせる。
            for state in owned.clone() {
                if !self
                    .feature_registry
                    .ensure_view_instance(&state.view, &state.instance, cx)
                {
                    continue;
                }
                self.feature_registry.activate_instance(
                    &state.view,
                    &state.instance,
                    state.resource.as_deref(),
                    state.visible,
                    cx,
                );
            }
            // タブが消えた個体は配線だけを外す。Session は終了しない（close 経路だけが終了する）。
            let stale = self
                .feature_registry
                .view_instances(&view)
                .into_iter()
                .filter(|instance| !wanted.contains(instance))
                .collect::<Vec<_>>();
            for instance in stale {
                self.feature_registry.release_instance(&view, &instance, cx);
            }
        }
        self.apply_view_requests(cx);
    }

    fn apply_view_requests(&mut self, cx: &mut Context<Self>) {
        for (view, request) in self.feature_registry.take_view_requests() {
            match request {
                ViewRequest::BindResource { instance, resource } => {
                    self.rebind_tab_resource(&instance, resource);
                }
                ViewRequest::OpenTab => {
                    self.open_new_tab_for_view(view, cx);
                }
            }
        }
    }

    /// タブの表示条件を、Layout の現在の配置から解決する。
    fn tab_states(&self) -> Vec<TabState> {
        self.shell
            .layout
            .placements()
            .into_iter()
            .filter_map(|(tab, _)| {
                let view = tab.view_id()?.clone();
                Some(TabState {
                    resource: tab.resource().map(ToOwned::to_owned),
                    visible: self.tab_visible(&tab),
                    instance: tab.instance_id(),
                    view,
                })
            })
            .collect()
    }

    /// タブが画面に出ているか。表示中パネルで選択されているタブだけを見る。
    fn tab_visible(&self, tab: &PanelTab) -> bool {
        self.shell.layout.visible_panels().any(|panel| {
            self.shell
                .visible_active(panel)
                .is_some_and(|active| active == tab)
        })
    }

    /// 外部 Resource を参照するタブの Resource を差し替える。個体 ID は変えない。
    fn rebind_tab_resource(&mut self, instance: &ViewInstanceId, resource: Option<String>) {
        let Some(current) = self
            .shell
            .layout
            .placements()
            .into_iter()
            .find(|(tab, _)| tab.instance_id() == *instance)
            .map(|(tab, _)| tab)
        else {
            return;
        };
        let next = current.with_resource(resource);
        if next != current {
            self.shell.layout.rebind_tab(&current, next);
        }
    }

    /// 同じ View のタブを、現在のパネルと同じ位置に1つ増やす。
    ///
    /// 個体化する View はタブごとに独立した実体を持つため、2つ目は新しい個体になる。
    pub(super) fn open_new_tab_for_view(&mut self, view: ViewId, cx: &mut Context<Self>) {
        let Some(declaration) = self.feature_registry.declaration(&view) else {
            return;
        };
        if !self
            .feature_registry
            .can_create_view(&view, declaration.instance_policy)
        {
            return;
        }
        let policy = declaration.instance_policy;
        let default_zone = declaration.default_zone.unwrap_or(ZonePosition::Bottom);
        let position = self
            .shell
            .focused_panel
            .as_ref()
            .and_then(|panel| self.shell.layout.zone_for_panel(panel))
            .filter(|position| *position != ZonePosition::Main)
            .unwrap_or(default_zone);
        let tab = match policy {
            protocol_types::extension_ui::ToolInstancePolicy::Shared => {
                self.shared_tab_for_view(&view)
            }
            protocol_types::extension_ui::ToolInstancePolicy::Multiple => {
                let Ok(instance) = self.shell.next_tool_instance(&view) else {
                    return;
                };
                self.new_tab_for(&view, instance, None)
            }
        };
        if let Ok(panel) = self.shell.layout.open_tab(position, tab) {
            let actual_zone = self.shell.layout.zone_for_panel(&panel).unwrap_or(position);
            self.shell.layout.set_panel_open(&panel, true);
            self.shell.layout.set_zone_open(actual_zone, true);
            self.shell.focused_panel = Some(panel);
        }
        self.refresh_feature_activation(cx);
        cx.notify();
    }

    /// 単一 View は復元済みの個体を再利用し、Resource を置き換えない。
    pub(super) fn shared_tab_for_view(&self, view: &ViewId) -> PanelTab {
        self.shell
            .layout
            .placements()
            .into_iter()
            .map(|(tab, _)| tab)
            .find(|tab| tab.view_id() == Some(view))
            .unwrap_or_else(|| PanelTab::tool(view.clone()))
    }

    /// 宣言に従ってタブを作る。外部 Resource を参照する宣言なら Resource を渡す。
    pub(super) fn new_tab_for(
        &self,
        view: &ViewId,
        instance: ViewInstanceId,
        resource: Option<String>,
    ) -> PanelTab {
        if self.tab_references_resource(view) {
            PanelTab::external(view.clone(), instance, resource)
        } else {
            PanelTab::tool_instance(view.clone(), instance)
        }
    }

    /// 宣言が外部 Resource の参照を求める View か。
    pub(super) fn tab_references_resource(&self, view: &ViewId) -> bool {
        self.feature_registry
            .declaration(view)
            .is_some_and(|declaration| {
                declaration.tab_reference
                    == protocol_types::extension_ui::TabReference::ExternalResource
            })
    }
}

#[cfg(test)]
mod tests;
