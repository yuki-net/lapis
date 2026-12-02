use crate::{DockLayout, PanelTab, ShellState, ViewInstanceId, extension_ui::FeatureRegistry};
use client_state::{
    ConversationViewState, DocumentTab, PanelLayoutViewState, TabRef, ZoneLayoutViewState,
};
use types::extension_ui::{ViewId, ZonePosition};

/// Host Terminal を参照する旧 Terminal タブの個体接頭辞。
///
/// 旧保存値は Resource の種類を View 名で持たないため、読み込み時だけこの
/// 接頭辞で個体を作る。新形式は View の宣言から個体名を決める。
const TERMINAL_INSTANCE_PREFIX: &str = "terminal:";

pub fn capture_view_state(shell: &ShellState) -> ConversationViewState {
    ConversationViewState {
        // 構造（タブ・Panel 構成）は Window 幅に関係なく共有する。
        // 寸法は端末ローカルで、受け手は適用時に自分の値を保つ。
        layout: Some(shell.layout.capture()),
        show_panel_controls: shell.show_panel_controls,
        workbench: Default::default(),
        workspace: None,
        chrome: Some(shell.chrome.layout().clone()),
    }
}

pub fn apply_view_state(
    mut view: ConversationViewState,
    shell: &mut ShellState,
    documents: &[DocumentTab],
    registry: &FeatureRegistry,
) {
    // 共有状態に含まれないアクティブタブは、このClientの現在の選択を残す。
    let local_layout = shell.layout.capture();
    if let Some(layout) = view.layout.as_mut() {
        for panel in layout.zones.iter_mut().flat_map(|zone| &mut zone.panels) {
            for tab in panel
                .tabs
                .iter_mut()
                .chain(&mut panel.pinned_tabs)
                .chain(panel.active_tab.iter_mut())
            {
                match tab {
                    TabRef::View {
                        view: Some(view), ..
                    }
                    | TabRef::Resource {
                        view: Some(view), ..
                    } => {
                        *view = registry
                            .resolve_view(&ViewId::new(view.as_str()))
                            .as_str()
                            .to_owned();
                    }
                    _ => {}
                }
            }
        }
        layout.retain_active_tabs_from(&local_layout);
        preserve_local_dimensions(layout, &local_layout);
    }
    let restored = view.layout.as_ref().and_then(|layout| {
        DockLayout::restore(layout, |reference| {
            let tab = deserialize_panel_tab(reference, registry)?;
            match &tab {
                PanelTab::Document(id) => documents.iter().any(|document| &document.id == id),
                // 外部 Resource を参照するタブは、Resource の実在確認を再アタッチ時に任せ、
                // 参照 ID だけで復元する。どの View が参照するかは宣言から決まる。
                PanelTab::Tool { resource, .. } if resource.is_some() => true,
                PanelTab::Tool { view, .. } => {
                    [
                        ZonePosition::Main,
                        ZonePosition::Left,
                        ZonePosition::Bottom,
                        ZonePosition::Right,
                    ]
                    .into_iter()
                    .flat_map(|position| registry.zone_contributions(position))
                    .any(|contribution| contribution.view.as_ref() == Some(view))
                        || matches!(reference, TabRef::View { view: Some(_), .. })
                }
            }
            .then_some(tab)
        })
    });
    shell.layout = restored.unwrap_or_default();
    shell.unregistered_view_types = shell
        .layout
        .placements()
        .into_iter()
        .filter_map(|(tab, _)| tab.view_id().cloned())
        .filter(|view| registry.declaration(view).is_none())
        .collect();
    shell.show_panel_controls = view.show_panel_controls;
    // 共有 Workbench には chrome を含めない。含まれない場合はこの端末の配置を残す。
    if let Some(chrome) = view.chrome.take() {
        shell.chrome.restore_layout(chrome);
    }
    shell.synchronize_documents(documents);
}

/// 共有された配置から構造だけを取り込み、寸法はこの端末の値を残す。
///
/// 構造は Host が共有する正本で、Zone の比率や Panel の配列比率は端末ごとに異なる。
fn preserve_local_dimensions(incoming: &mut ZoneLayoutViewState, local: &ZoneLayoutViewState) {
    for zone in &mut incoming.zones {
        let Some(local_zone) = local
            .zones
            .iter()
            .find(|candidate| candidate.position == zone.position)
        else {
            continue;
        };
        zone.extent_ratio = local_zone.extent_ratio;
        if let (Some(incoming_layout), Some(local_layout)) = (&mut zone.layout, &local_zone.layout)
        {
            preserve_arrangement_weights(incoming_layout, local_layout);
        }
    }
}

/// Panel 構成が同じ配列だけ、この端末の比率を残す。
/// 構成が変わった配列は新しい構造として共有値を使う。
fn preserve_arrangement_weights(incoming: &mut PanelLayoutViewState, local: &PanelLayoutViewState) {
    if !same_panel_structure(incoming, local) {
        return;
    }
    let (
        PanelLayoutViewState::Arrangement {
            children: incoming_children,
            weights: incoming_weights,
            ..
        },
        PanelLayoutViewState::Arrangement {
            children: local_children,
            weights: local_weights,
            ..
        },
    ) = (incoming, local)
    else {
        return;
    };
    if incoming_weights.len() != local_weights.len() {
        return;
    }
    incoming_weights.clone_from(local_weights);
    for (incoming_child, local_child) in incoming_children.iter_mut().zip(local_children) {
        preserve_arrangement_weights(incoming_child, local_child);
    }
}

/// Panel ID の並びと入れ子の軸が同じなら同じ構造とみなす。
fn same_panel_structure(a: &PanelLayoutViewState, b: &PanelLayoutViewState) -> bool {
    match (a, b) {
        (PanelLayoutViewState::Panel { id: a }, PanelLayoutViewState::Panel { id: b }) => a == b,
        (
            PanelLayoutViewState::Arrangement {
                direction: a_direction,
                children: a_children,
                ..
            },
            PanelLayoutViewState::Arrangement {
                direction: b_direction,
                children: b_children,
                ..
            },
        ) => {
            a_direction == b_direction
                && a_children.len() == b_children.len()
                && a_children
                    .iter()
                    .zip(b_children)
                    .all(|(a, b)| same_panel_structure(a, b))
        }
        _ => false,
    }
}

fn deserialize_panel_tab(value: &TabRef, registry: &FeatureRegistry) -> Option<PanelTab> {
    match value {
        TabRef::Document { id } => Some(PanelTab::Document(id.clone())),
        TabRef::Resource { view, id } => {
            // View 未指定の旧形式は Terminal として保存されていた。
            let view = view
                .as_deref()
                .map(|view| registry.resolve_view(&ViewId::new(view)))
                .or_else(|| {
                    let terminal = registry.resolve_view(&ViewId::new(crate::ids::VIEW_TERMINAL));
                    (value.legacy_terminal_id().is_some()
                        && registry.declaration(&terminal).is_some_and(|declaration| {
                            declaration.tab_reference
                                == types::extension_ui::TabReference::ExternalResource
                        }))
                    .then_some(terminal)
                })?;
            let instance = if view == registry.resolve_view(&ViewId::new(crate::ids::VIEW_TERMINAL))
            {
                ViewInstanceId::new(format!("{TERMINAL_INSTANCE_PREFIX}{id}"))
            } else {
                ViewInstanceId::new(format!(
                    "resource:{}:{}:{id}",
                    view.as_str().len(),
                    view.as_str()
                ))
            };
            Some(PanelTab::external(view, instance, Some(id.clone())))
        }
        TabRef::View { id, view } => {
            if id.is_empty() {
                return None;
            }
            // ViewInstanceIdは "shared:<view>" か "<view>:<token>" の形を取る。
            let view = view.as_deref().unwrap_or_else(|| {
                id.strip_prefix("shared:")
                    .or_else(|| id.split_once(':').map(|(view, _)| view))
                    .unwrap_or(id.as_str())
            });
            if view.is_empty() {
                return None;
            }
            Some(PanelTab::tool_instance(
                registry.resolve_view(&ViewId::new(view)),
                id.clone(),
            ))
        }
    }
}

#[cfg(test)]
mod tests;
