use gpui::{AnyView, App};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::rc::Rc;

use protocol_types::extension_ui::{
    ActivationCondition, CommandId, ContributedView, FeatureDescriptor, FeatureId, FeatureKind,
    PersistedResource, ToolInstancePolicy, UiContribution, UiSlot, ViewId, ViewInstanceId,
    ViewVisibility, WorkspaceCapabilityId, ZonePosition,
};

use super::ActivationEvent;

/// タブの表示状態と Resource を扱う機能からの要求。
///
/// 機能は Layout を所有しない。タブの Resource 差し替えや新しいタブの追加は
/// 要求として返し、Shell が Layout に適用する。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ViewRequest {
    /// タブの参照先 Resource を差し替える。個体 ID は変えない。
    BindResource {
        instance: ViewInstanceId,
        resource: Option<String>,
    },
    OpenTab,
}

/// 宣言された View の個体を所有する機能が実装する内部契約。
///
/// [`FeatureRegistry`] は個体 ID と表示状態を解決し、Entity の生成・表示状態の
/// 反映・Resource の接続と終了はこの契約の実装（feature 自身）が行う。
/// Shell は View の種類で分岐せず、この契約だけを呼ぶ。
pub trait ViewLifecycle {
    fn create(&mut self, _instance: &ViewInstanceId, _cx: &mut App) -> Option<AnyView> {
        None
    }

    /// 外部の変更通知を購読し始める。`notify` は Shell へ再同期を促し、
    /// Shell が既に解放されていれば `false` を返す。
    fn start(&mut self, _notify: ViewNotifier, _cx: &mut App) {}

    /// タブの表示状態と参照先 Resource を個体へ伝える。
    fn activate(
        &mut self,
        _instance: &ViewInstanceId,
        _resource: Option<&str>,
        _visible: bool,
        _cx: &mut App,
    ) {
    }

    /// タブが Layout から消えた。所有 Resource は終了せず、個体への配線だけを外す。
    fn release(&mut self, _instance: &ViewInstanceId) {}

    /// タブを閉じた。この個体が所有する Resource を終了する。
    fn deactivate(&mut self, _instance: &ViewInstanceId, _cx: &mut App) {}

    /// 明示的に閉じると、実行中または状態未確定の Resource が失われるか。
    fn requires_close_confirmation(&self, _instance: &ViewInstanceId, _cx: &App) -> bool {
        false
    }

    /// 外部の変更通知を受けた。表示中の個体へ再取得を促す。
    fn changed(&mut self, _cx: &mut App) {}

    /// タブの表示状態と Resource を扱う機能からの要求を取り出す。
    fn take_requests(&mut self) -> Vec<ViewRequest> {
        Vec::new()
    }

    /// 機能が所有する Resource の永続化用サマリー。`kind` と payload は所有機能が決める。
    fn persisted_resources(&self, _cx: &App) -> Vec<PersistedResource> {
        Vec::new()
    }

    /// 機能が所有する Resource の所有者（Task）。
    fn resource_owner(&self, _cx: &App) -> Option<protocol_types::editor_core::ConversationId> {
        None
    }
}

pub type SharedLifecycle = Rc<RefCell<dyn ViewLifecycle>>;

/// 機能から Shell への再同期通知。Shell が既に解放されていれば `false`。
pub type ViewNotifier = Rc<dyn Fn(&mut App) -> bool>;

/// 単一実体を共有する View の個体 ID。個体の命名は Client 側の配置規則とする。
pub fn shared_tool_instance(view: &ViewId) -> ViewInstanceId {
    ViewInstanceId::new(format!("shared:{}", view.as_str()))
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FeatureState {
    pub installed: bool,
    pub loaded: bool,
    pub running: bool,
}

/// 宣言登録の失敗理由。重複 ID とアイコン欠落を呼び出し側で区別する。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FeatureRegistrationError {
    Duplicate(FeatureId),
    MissingIcon(FeatureId),
}

/// 宣言（`FeatureDescriptor`）を受けて、表示状態と GPUI の実体を解決する内部レジストリ。
#[derive(Default)]
pub struct FeatureRegistry {
    descriptors: BTreeMap<FeatureId, FeatureDescriptor>,
    states: HashMap<FeatureId, FeatureState>,
    active_views: HashMap<UiSlot, ViewId>,
    visible_views: HashSet<ViewId>,
    shared_views: HashMap<ViewId, AnyView>,
    lifecycles: HashMap<ViewId, SharedLifecycle>,
    started: HashSet<ViewId>,
    instances: HashMap<ViewInstanceId, (ViewId, AnyView)>,
    unavailable_views: HashSet<ViewId>,
    view_open_commands: HashMap<ViewId, CommandId>,
    view_aliases: HashMap<ViewId, ViewId>,
    /// 提供元 ID ごとの宣言済み View。差し替えと OFF に使う。
    provider_views: HashMap<String, Vec<ViewId>>,
    /// View とクライアント描画器の種別。提供元とは独立する。
    content_types: HashMap<ViewId, String>,
    /// クライアント native 描画器の登録。提供元ごとではなく共有する。
    content_renderers: HashMap<String, SharedLifecycle>,
    workspace_open: bool,
    capabilities: HashSet<WorkspaceCapabilityId>,
    active_commands: HashSet<CommandId>,
    active_language: Option<protocol_types::language::LanguageId>,
}

/// 宣言の表示条件を、Client が持つ現在の状態で評価する。
fn is_visible(
    visibility: &ViewVisibility,
    workspace_open: bool,
    capabilities: &HashSet<WorkspaceCapabilityId>,
) -> bool {
    match visibility {
        ViewVisibility::Always => true,
        ViewVisibility::WorkspaceOpen => workspace_open,
        ViewVisibility::WorkspaceCapability(capability) => capabilities.contains(capability),
    }
}

mod features;
mod runtime;
#[cfg(test)]
mod tests;
