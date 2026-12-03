use super::PanelTab;
use protocol_types::extension_ui::ZonePosition;

pub fn serialize_tab(tab: &PanelTab) -> client_state::TabRef {
    match tab {
        PanelTab::Document(id) => client_state::TabRef::Document { id: id.clone() },
        PanelTab::Tool {
            instance, resource, ..
        } => match resource {
            // 外部 Resource を参照するタブは、Resource ID を保存して復元する。
            // Resource の種類（Host の Session など）は View の宣言が決める。
            Some(resource) => client_state::TabRef::Resource {
                view: tab.view_id().map(|view| view.as_str().to_owned()),
                id: resource.clone(),
            },
            None => client_state::TabRef::View {
                id: instance.as_str().to_owned(),
                view: tab.view_id().map(|view| view.as_str().to_owned()),
            },
        },
    }
}

/// 保存された参照が、復元したタブと同じ個体・Resource を指すか。
///
/// 保存値と復元後のタブは、旧形式の読み替えで `view` の有無が変わり得る。
/// ピン留めの一致は、参照の表記ではなく個体・Resource の同一性で判定する。
pub fn tab_refers_to(reference: &client_state::TabRef, tab: &PanelTab) -> bool {
    match (reference, tab) {
        (client_state::TabRef::Document { id }, PanelTab::Document(tab_id)) => id == tab_id,
        (client_state::TabRef::Resource { id, view }, PanelTab::Tool { .. }) => {
            tab.resource() == Some(id.as_str())
                && view
                    .as_ref()
                    .is_none_or(|view| tab.view_id().is_some_and(|id| id.as_str() == view))
        }
        (client_state::TabRef::View { id, view }, PanelTab::Tool { .. }) => {
            tab.instance_id().as_str() == id
                && view
                    .as_ref()
                    .is_none_or(|view| tab.view_id().is_some_and(|id| id.as_str() == view))
        }
        _ => false,
    }
}

pub fn zone_position(value: &str) -> Option<ZonePosition> {
    match value {
        "main" => Some(ZonePosition::Main),
        "left" => Some(ZonePosition::Left),
        "bottom" => Some(ZonePosition::Bottom),
        "right" => Some(ZonePosition::Right),
        _ => None,
    }
}

pub fn zone_position_name(position: ZonePosition) -> &'static str {
    match position {
        ZonePosition::Main => "main",
        ZonePosition::Left => "left",
        ZonePosition::Bottom => "bottom",
        ZonePosition::Right => "right",
    }
}
