use desktop_client::{ConversationViewState, ViewBindingState, ViewScopeState, WorkbenchViewState};
use std::collections::BTreeMap;

/// 表示上のView所属です。Resourceの所有権や実行中Sessionを表しません。
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ViewScope {
    SharedWorkbench,
    Resource(String),
}

/// ViewInstanceに対する表示所属の変更を識別するキーです。
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ViewInstanceKey(String);

impl ViewInstanceKey {
    pub fn new(value: impl Into<String>) -> Option<Self> {
        let value = value.into();
        (!value.is_empty()).then_some(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Shellの配置とViewの表示所属を接続するUI専用状態です。
///
/// Layout自体は`ConversationViewState.layout`が正本で、ここではViewごとの
/// 所属だけを保持します。HostのResource所有権は変更しません。
#[derive(Clone, Debug, Default)]
pub struct WorkbenchState {
    bindings: BTreeMap<ViewInstanceKey, ViewScope>,
}

impl WorkbenchState {
    pub fn restore_persisted(&mut self, view: &WorkbenchViewState) {
        self.bindings = view
            .bindings
            .iter()
            .filter_map(|binding| {
                Some((
                    ViewInstanceKey::new(binding.view.clone())?,
                    view_scope_from_state(&binding.scope),
                ))
            })
            .collect();
    }

    pub fn persisted_view(&self, view: &mut ConversationViewState) {
        view.workbench = WorkbenchViewState {
            bindings: self
                .bindings
                .iter()
                .map(|(view, scope)| ViewBindingState {
                    view: view.0.clone(),
                    scope: view_scope_state(scope),
                })
                .collect(),
        };
    }

    /// Viewの表示上の所属だけを変更します。HostのResourceには触れません。
    pub fn bind_view(&mut self, view: ViewInstanceKey, scope: ViewScope) {
        self.bindings.insert(view, scope);
    }

    pub fn ensure_view_binding(&mut self, view: ViewInstanceKey, scope: ViewScope) {
        self.bindings.entry(view).or_insert(scope);
    }

    pub fn view_scope(&self, view: &ViewInstanceKey) -> Option<&ViewScope> {
        self.bindings.get(view)
    }
}

fn view_scope_state(scope: &ViewScope) -> ViewScopeState {
    match scope {
        ViewScope::SharedWorkbench => ViewScopeState::SharedWorkbench,
        ViewScope::Resource(resource) => ViewScopeState::Resource(resource.clone()),
    }
}

fn view_scope_from_state(scope: &ViewScopeState) -> ViewScope {
    match scope {
        ViewScopeState::SharedWorkbench => ViewScope::SharedWorkbench,
        ViewScopeState::Resource(resource) => ViewScope::Resource(resource.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_binding_moves_display_scope_without_changing_resource_identity() {
        let mut state = WorkbenchState::default();
        let key = ViewInstanceKey::new("terminal:terminal-1").unwrap();
        let scope = ViewScope::Resource("terminal-a".to_owned());
        state.bind_view(key.clone(), scope.clone());
        assert_eq!(state.view_scope(&key), Some(&scope));
        assert_eq!(key.as_str(), "terminal:terminal-1");
    }

    #[test]
    fn persisted_workbench_state_round_trips_bindings() {
        let mut state = WorkbenchState::default();
        let key = ViewInstanceKey::new("terminal:terminal-1").unwrap();
        state.bind_view(key, ViewScope::Resource("terminal-a".to_owned()));
        let mut view = ConversationViewState::default();
        state.persisted_view(&mut view);

        let mut restored = WorkbenchState::default();
        restored.restore_persisted(&view.workbench);
        assert_eq!(
            restored.view_scope(&ViewInstanceKey::new("terminal:terminal-1").unwrap()),
            Some(&ViewScope::Resource("terminal-a".to_owned()))
        );
    }
}
