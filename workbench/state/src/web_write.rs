//! Web が Workbench を Host へ書き戻すときの view の組み立て。
//!
//! 文書保存とパネル操作などの明示的な表示変更で、構造の正本を分ける。
//! 文書保存は Host で確定済みの構造をそのまま使い、Web の古い表示で
//! 他の Client のレイアウトを巻き戻さない。

use workbench::{ConversationViewState, SharedWorkspaceView, VersionedViewState};

/// 文書保存で送る view。構造（layout / パネル表示 / workbench）は Host の確定値、
/// 共有文書状態はこの Client の現在値を使う。
///
/// Host の確定値が無い場合は `None`。文書保存から Workbench を新規作成しない。
pub(crate) fn document_save_view(
    confirmed: Option<&VersionedViewState>,
    workspace: SharedWorkspaceView,
) -> Option<ConversationViewState> {
    let view = confirmed?.view.as_ref()?;
    Some(ConversationViewState {
        layout: view.layout.clone(),
        show_panel_controls: view.show_panel_controls,
        workbench: view.workbench.clone(),
        workspace: Some(workspace),
    })
}

/// 明示的な表示変更で送る view。渡された構造と現在の共有文書状態を合成する。
///
/// 共有先へアクティブタブを漏らさないよう、構造は `for_shared_workbench` で整える。
pub(crate) fn explicit_view(
    view: &ConversationViewState,
    workspace: SharedWorkspaceView,
) -> ConversationViewState {
    let mut shared = view.clone().for_shared_workbench();
    shared.workspace = Some(workspace);
    shared
}

/// 送る値が Host の確定値と同一か。同一なら送信して revision を進めない。
pub(crate) fn is_confirmed(
    confirmed: Option<&VersionedViewState>,
    view: &ConversationViewState,
) -> bool {
    confirmed.and_then(|state| state.view.as_ref()) == Some(view)
}

#[cfg(test)]
mod tests {
    use super::*;
    use editor_core::WorkspaceId;
    use std::sync::{Arc, Mutex};
    use workbench::{
        TabRef, WorkbenchConnection, WorkbenchSubscription, WorkbenchUpdate, ZoneLayoutViewState,
        ZonePanelViewState, ZoneViewState,
    };

    fn view_with_tabs(tabs: &[&str]) -> ConversationViewState {
        ConversationViewState {
            layout: Some(ZoneLayoutViewState {
                version: workbench::ZONE_LAYOUT_VERSION,
                zones: vec![ZoneViewState {
                    position: "main".to_owned(),
                    open: true,
                    extent_ratio: 1.0,
                    layout: None,
                    panels: vec![ZonePanelViewState {
                        id: "panel".to_owned(),
                        active_tab: tabs.first().map(|id| TabRef::Document {
                            id: editor_core::DocumentId::new(*id),
                        }),
                        tabs: tabs
                            .iter()
                            .map(|id| TabRef::Document {
                                id: editor_core::DocumentId::new(*id),
                            })
                            .collect(),
                        pinned_tabs: Vec::new(),
                        open: true,
                    }],
                }],
                bottom_span_left: false,
                bottom_span_right: false,
            }),
            ..Default::default()
        }
    }

    fn tab_ids(view: &ConversationViewState) -> Vec<&str> {
        view.layout
            .as_ref()
            .and_then(|layout| layout.zones.first())
            .and_then(|zone| zone.panels.first())
            .map(|panel| {
                panel
                    .tabs
                    .iter()
                    .map(|tab| match tab {
                        TabRef::Document { id } => id.as_str(),
                        _ => "",
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn shared_workspace(workspace: &WorkspaceId) -> SharedWorkspaceView {
        SharedWorkspaceView {
            workspace_id: workspace.clone(),
            open_documents: Vec::new(),
            active_path: None,
            active_document_id: None,
        }
    }

    #[derive(Default)]
    struct Store {
        state: Mutex<VersionedViewState>,
    }

    impl WorkbenchConnection for Store {
        fn get(&self, _: &WorkspaceId) -> Result<VersionedViewState, String> {
            Ok(self.state.lock().unwrap().clone())
        }
        fn update(
            &self,
            _: &WorkspaceId,
            expected: u64,
            view: ConversationViewState,
        ) -> Result<WorkbenchUpdate, String> {
            let mut state = self.state.lock().unwrap();
            if state.update(expected, view).is_err() {
                return Ok(WorkbenchUpdate::Conflict(state.clone()));
            }
            Ok(WorkbenchUpdate::Updated(state.clone()))
        }
        fn subscribe(&self, _: &WorkspaceId) -> Result<Box<dyn WorkbenchSubscription>, String> {
            Err("unused".into())
        }
    }

    /// Desktop が後から共有したレイアウトを、Web の文書保存が巻き戻さない。
    #[test]
    fn document_save_keeps_the_confirmed_layout_after_another_client_changes_it() {
        let store = Arc::new(Store::default());
        let workspace = WorkspaceId::new("workspace");
        let mut desktop = crate::WorkbenchSync::new(store.clone());
        let mut web = crate::WorkbenchSync::new(store.clone());
        desktop.open(workspace.clone()).unwrap();
        web.open(workspace.clone()).unwrap();

        // Web が起動時に読んだレイアウト A と、Desktop が後から共有したレイアウト B。
        let layout_a = view_with_tabs(&["web"]);
        assert!(matches!(
            desktop.save(view_with_tabs(&["desktop"])).unwrap(),
            crate::WorkbenchSyncResult::Updated(_)
        ));
        let confirmed = web
            .refresh()
            .unwrap()
            .expect("Desktop の変更を取得できません");
        assert_eq!(tab_ids(confirmed.view.as_ref().unwrap()), ["desktop"]);

        // 文書保存は確定値 B の構造を使い、Web の A を送らない。
        let outgoing = document_save_view(Some(&confirmed), shared_workspace(&workspace))
            .expect("確定値があるのに文書保存の view を作れません");
        assert_eq!(tab_ids(&outgoing), ["desktop"]);
        assert_ne!(tab_ids(&outgoing), tab_ids(&layout_a));

        // 実際に書き込んでも Host のレイアウトは B のまま。
        assert!(matches!(
            web.save(outgoing).unwrap(),
            crate::WorkbenchSyncResult::Updated(_)
        ));
        let host = store.state.lock().unwrap().clone();
        assert_eq!(
            tab_ids(host.view.as_ref().unwrap()),
            ["desktop"],
            "文書保存で Desktop のレイアウトを巻き戻しました"
        );
    }

    /// パネル操作などの明示的な表示変更だけが Web の構造を送る。
    #[test]
    fn explicit_publish_sends_the_web_layout() {
        let store = Arc::new(Store::default());
        let workspace = WorkspaceId::new("workspace");
        let mut desktop = crate::WorkbenchSync::new(store.clone());
        let mut web = crate::WorkbenchSync::new(store.clone());
        desktop.open(workspace.clone()).unwrap();
        web.open(workspace.clone()).unwrap();

        let layout_a = view_with_tabs(&["web"]);
        assert!(matches!(
            desktop.save(view_with_tabs(&["desktop"])).unwrap(),
            crate::WorkbenchSyncResult::Updated(_)
        ));
        let confirmed = web
            .refresh()
            .unwrap()
            .expect("Desktop の変更を取得できません");

        let outgoing = explicit_view(&layout_a, shared_workspace(&workspace));
        assert_eq!(tab_ids(&outgoing), ["web"]);
        assert!(!is_confirmed(Some(&confirmed), &outgoing));

        assert!(matches!(
            web.save(outgoing).unwrap(),
            crate::WorkbenchSyncResult::Updated(_)
        ));
        let host = store.state.lock().unwrap().clone();
        assert_eq!(tab_ids(host.view.as_ref().unwrap()), ["web"]);

        // 同じ表示の再送は確定値と一致するため、revision を進めない。
        let repeated = explicit_view(&layout_a, shared_workspace(&workspace));
        assert!(is_confirmed(Some(&host), &repeated));
    }

    #[test]
    fn document_save_does_not_create_a_workbench_without_a_confirmed_value() {
        let workspace = WorkspaceId::new("workspace");
        assert!(
            document_save_view(None, shared_workspace(&workspace)).is_none(),
            "Host 未確定の文書保存から Workbench を作りました"
        );
        assert!(
            document_save_view(
                Some(&VersionedViewState {
                    revision: 0,
                    view: None,
                }),
                shared_workspace(&workspace),
            )
            .is_none(),
            "表示値を持たない確定値から Workbench を作りました"
        );
    }
}
