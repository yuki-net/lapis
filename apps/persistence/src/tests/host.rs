use std::sync::{Arc, Mutex};

use ::protocol_types::workspace::WorkspaceError;
use client_state::{
    ConversationRecord, ConversationRepository, ConversationState, Project, WorkbenchSync,
    WorkbenchWatch,
};
use protocol_types::editor_core::{ConversationId, WorkspaceId};
use protocol_types::workbench::WorkbenchConnection;

use crate::{HostConversationRepository, LocalConversationRepository};

use super::support::*;

#[test]
fn host_shared_view_excludes_client_active_tabs_while_local_save_keeps_them() {
    let directory = tempfile::tempdir().unwrap();
    let local = Arc::new(LocalConversationRepository::new(
        directory.path().join("conversations.json"),
    ));
    let workbench = Arc::new(SharedWorkbench::default());
    let workspace = WorkspaceId::new("workspace-1");
    let repository =
        HostConversationRepository::new(local.clone(), workbench.clone(), WorkbenchWatch::new());
    repository.set_workspace(Some(&workspace));
    let mut record = conversation_record(directory.path());
    record.view = view_with_active_tabs();

    // debounceのsave経路でも共有状態にアクティブタブを残さない。
    repository
        .save(
            &Default::default(),
            &[],
            std::slice::from_ref(&record),
            &record.id,
        )
        .unwrap();
    {
        let state = workbench.state.lock().unwrap();
        let view = state.view.as_ref().unwrap();
        assert_eq!(view.workspace.as_ref().unwrap().workspace_id, workspace);
        assert_shared_view_has_no_active_tabs(view);
    }

    // Repositoryのpublish_workbench経路でも同様。
    let mut changed = record.view.clone();
    changed.show_panel_controls = false;
    repository
        .publish_workbench(&changed, &record.workspace)
        .unwrap();
    assert_shared_view_has_no_active_tabs(workbench.state.lock().unwrap().view.as_ref().unwrap());

    // ローカル保存は自Clientの復元用なのでアクティブタブを残す。
    let restored = local.load().unwrap();
    let restored = &restored.1[0].view;
    assert_eq!(
        active_tab_id(restored.layout.as_ref().unwrap()),
        Some("doc-a")
    );
}

#[test]
fn host_conversation_repository_publishes_the_workbench_view() {
    let directory = tempfile::tempdir().unwrap();
    let local = Arc::new(LocalConversationRepository::new(
        directory.path().join("conversations.json"),
    ));
    let workbench = Arc::new(SharedWorkbench::default());
    let workspace = WorkspaceId::new("workspace-1");
    let repository =
        HostConversationRepository::new(local, workbench.clone(), WorkbenchWatch::new());
    repository.set_workspace(Some(&workspace));
    let record = conversation_record(directory.path());
    repository
        .save(
            &Default::default(),
            &[],
            std::slice::from_ref(&record),
            &record.id,
        )
        .unwrap();
    let state = workbench.state.lock().unwrap();
    assert_eq!(state.revision, 1);
    let view = state.view.as_ref().unwrap();
    assert_eq!(view.workspace.as_ref().unwrap().workspace_id, workspace);
}

#[test]
fn workbench_changes_reach_the_host_before_local_persistence() {
    let directory = tempfile::tempdir().unwrap();
    let local_path = directory.path().join("conversations.json");
    let local = Arc::new(LocalConversationRepository::new(local_path.clone()));
    let workbench = Arc::new(SharedWorkbench::default());
    let workspace = WorkspaceId::new("workspace-1");
    let repository =
        HostConversationRepository::new(local, workbench.clone(), WorkbenchWatch::new());
    repository.set_workspace(Some(&workspace));
    let record = conversation_record(directory.path());
    let mut view = record.view.clone();
    view.show_panel_controls = false;
    let mut subscriber = workbench.subscribe(&workspace).unwrap();

    repository
        .publish_workbench(&view, &record.workspace)
        .unwrap();

    assert_eq!(
        subscriber
            .recv_timeout(std::time::Duration::from_secs(1))
            .unwrap(),
        Some(1),
        "ローカル保存前に他のClientへ通知されません"
    );
    assert!(
        !local_path.exists(),
        "通知だけの経路でローカル保存が発生しています"
    );
    let state = workbench.state.lock().unwrap();
    assert_eq!(state.revision, 1);
    assert_eq!(
        state.view.as_ref().map(|view| view.show_panel_controls),
        Some(false)
    );

    // 同じ表示の再通知はrevisionを進めない。
    drop(state);
    repository
        .publish_workbench(&view, &record.workspace)
        .unwrap();
    assert_eq!(workbench.state.lock().unwrap().revision, 1);
}

struct ObservingLocal {
    workbench: Arc<SharedWorkbench>,
    revision_during_save: Mutex<Option<u64>>,
}

impl ConversationRepository for ObservingLocal {
    fn load(&self) -> Result<ConversationState, WorkspaceError> {
        Ok(Default::default())
    }

    fn save(
        &self,
        _: &ConversationState,
        _: &[Project],
        _: &[ConversationRecord],
        _: &ConversationId,
    ) -> Result<(), WorkspaceError> {
        *self.revision_during_save.lock().unwrap() =
            Some(self.workbench.state.lock().unwrap().revision);
        Ok(())
    }
}

#[test]
fn repository_save_notifies_the_host_before_writing_local_state() {
    let directory = tempfile::tempdir().unwrap();
    let workbench = Arc::new(SharedWorkbench::default());
    let local = Arc::new(ObservingLocal {
        workbench: workbench.clone(),
        revision_during_save: Mutex::new(None),
    });
    let workspace = WorkspaceId::new("workspace-1");
    let repository =
        HostConversationRepository::new(local.clone(), workbench, WorkbenchWatch::new());
    repository.set_workspace(Some(&workspace));
    let record = conversation_record(directory.path());

    repository
        .save(
            &Default::default(),
            &[],
            std::slice::from_ref(&record),
            &record.id,
        )
        .unwrap();

    assert_eq!(
        *local.revision_during_save.lock().unwrap(),
        Some(1),
        "ローカル保存の開始前にHostへ通知されていません"
    );
}

#[test]
fn remote_tab_changes_are_published_and_advance_the_next_local_save() {
    let directory = tempfile::tempdir().unwrap();
    let local = Arc::new(LocalConversationRepository::new(
        directory.path().join("conversations.json"),
    ));
    let workbench = Arc::new(SharedWorkbench::default());
    let workspace = WorkspaceId::new("workspace-1");
    let watch = WorkbenchWatch::new();
    let (subscribed, subscription) = std::sync::mpsc::channel();
    *workbench.subscription_observer.lock().unwrap() = Some(subscribed);
    let repository = HostConversationRepository::new(local, workbench.clone(), watch.clone());
    repository.set_workspace(Some(&workspace));
    subscription
        .recv_timeout(std::time::Duration::from_secs(2))
        .expect("Workbench購読が開始されませんでした");

    let mut remote = WorkbenchSync::new(workbench.clone());
    remote.open(workspace).unwrap();

    for (expected_revision, tabs) in [
        (1, vec!["doc-a", "doc-b"]),
        (2, vec!["doc-b", "doc-a"]),
        (3, vec!["doc-b"]),
    ] {
        assert!(matches!(
            remote.save(tabs_view(&tabs)).unwrap(),
            client_state::WorkbenchSyncResult::Updated(_)
        ));
        let (revision, view) = wait_for_workbench(&watch, expected_revision - 1);
        assert_eq!(revision, expected_revision);
        assert_eq!(tab_ids(&view), tabs);
    }

    // リモート変更を取り込んだrevisionでローカル保存が通り、競合しない。
    let record = conversation_record(directory.path());
    repository
        .save(
            &Default::default(),
            &[],
            std::slice::from_ref(&record),
            &record.id,
        )
        .unwrap();
    assert_eq!(workbench.state.lock().unwrap().revision, 4);
}

#[test]
fn without_workspace_save_stays_local_and_the_connection_is_untouched() {
    let directory = tempfile::tempdir().unwrap();
    let workbench = Arc::new(TrackedWorkbench::new());
    let (repository, local) =
        tracked_repository(directory.path(), &workbench, &WorkbenchWatch::new());
    let record = conversation_record(directory.path());

    repository
        .save(
            &Default::default(),
            &[],
            std::slice::from_ref(&record),
            &record.id,
        )
        .unwrap();

    assert_eq!(local.load().unwrap().1.len(), 1);
    assert!(
        workbench.calls().is_empty(),
        "Workspace が無い間は open も購読も更新もしない: {:?}",
        workbench.calls()
    );
}

#[test]
fn setting_a_workspace_opens_and_subscribes_it_and_publishes_saves_there() {
    let directory = tempfile::tempdir().unwrap();
    let workbench = Arc::new(TrackedWorkbench::new());
    let (repository, _local) =
        tracked_repository(directory.path(), &workbench, &WorkbenchWatch::new());
    let workspace = WorkspaceId::new("workspace-a");
    repository.set_workspace(Some(&workspace));

    assert!(
        workbench.wait_subscribe(&workspace),
        "Workbench購読が開始されませんでした"
    );
    assert!(
        workbench
            .calls()
            .contains(&TrackedCall::Get(workspace.clone()))
    );

    let record = conversation_record(directory.path());
    repository
        .save(
            &Default::default(),
            &[],
            std::slice::from_ref(&record),
            &record.id,
        )
        .unwrap();

    assert!(
        workbench
            .calls()
            .contains(&TrackedCall::Update(workspace.clone())),
        "save は現在の Workspace へ公開する: {:?}",
        workbench.calls()
    );
    assert!(
        !workbench
            .calls()
            .iter()
            .any(|call| matches!(call, TrackedCall::Update(other) if *other != workspace)),
        "他の Workspace へは公開しない: {:?}",
        workbench.calls()
    );
}

#[test]
fn switching_workspaces_stops_the_old_subscription_and_publishes_to_the_new_one() {
    let directory = tempfile::tempdir().unwrap();
    let workbench = Arc::new(TrackedWorkbench::new());
    let watch = WorkbenchWatch::new();
    let (repository, _local) = tracked_repository(directory.path(), &workbench, &watch);
    let first = WorkspaceId::new("workspace-a");
    let second = WorkspaceId::new("workspace-b");
    repository.set_workspace(Some(&first));
    assert!(workbench.wait_subscribe(&first));
    // open の get と購読 thread の初回取り込みが済むまで待つ。
    assert!(
        workbench.wait_for(|state| state
            .calls
            .iter()
            .filter(|call| matches!(call, TrackedCall::Get(id) if *id == first))
            .count()
            >= 2),
        "購読 thread の初回取り込みが終わりませんでした"
    );

    repository.set_workspace(Some(&second));
    assert!(
        workbench.wait_subscribe(&second),
        "新しい Workspace の購読が始まりませんでした"
    );

    // 古い Workspace の購読 thread は停止済み: 以降の変更を取り込まない。
    let gets_of_first =
        workbench.count(|call| matches!(call, TrackedCall::Get(id) if *id == first));
    workbench.update_remote(&first, tabs_view(&["doc-remote"]));
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(
        workbench.count(|call| matches!(call, TrackedCall::Get(id) if *id == first)),
        gets_of_first,
        "停止した Workspace の購読 thread がまだ正本を取得しています"
    );
    assert_eq!(
        watch.revision(),
        u64::MAX,
        "停止した Workspace の変更を watch へ公開しました"
    );

    // 新しい Workspace への保存はそちらへ公開される。
    let record = conversation_record(directory.path());
    repository
        .save(
            &Default::default(),
            &[],
            std::slice::from_ref(&record),
            &record.id,
        )
        .unwrap();
    assert!(
        workbench
            .calls()
            .contains(&TrackedCall::Update(second.clone())),
        "切替後の save は新しい Workspace へ公開する: {:?}",
        workbench.calls()
    );
}

#[test]
fn closing_the_workspace_stops_sharing_and_keeps_local_saves() {
    let directory = tempfile::tempdir().unwrap();
    let workbench = Arc::new(TrackedWorkbench::new());
    let watch = WorkbenchWatch::new();
    let (repository, local) = tracked_repository(directory.path(), &workbench, &watch);
    let workspace = WorkspaceId::new("workspace-a");
    repository.set_workspace(Some(&workspace));
    assert!(workbench.wait_subscribe(&workspace));
    assert!(workbench.wait_for(|state| {
        state
            .calls
            .iter()
            .filter(|call| matches!(call, TrackedCall::Get(id) if *id == workspace))
            .count()
            >= 2
    }));

    repository.set_workspace(None);
    let record = conversation_record(directory.path());
    repository
        .save(
            &Default::default(),
            &[],
            std::slice::from_ref(&record),
            &record.id,
        )
        .unwrap();

    assert_eq!(local.load().unwrap().1.len(), 1);
    assert!(
        !workbench
            .calls()
            .iter()
            .any(|call| matches!(call, TrackedCall::Update(_))),
        "Workspace を閉じた後は Host へ公開しない: {:?}",
        workbench.calls()
    );
    workbench.update_remote(&workspace, tabs_view(&["doc-remote"]));
    std::thread::sleep(std::time::Duration::from_millis(300));
    assert_eq!(
        watch.revision(),
        u64::MAX,
        "閉じた Workspace の変更を watch へ公開しました"
    );
}

#[test]
fn re_setting_the_same_workspace_does_not_restart_the_sync() {
    let directory = tempfile::tempdir().unwrap();
    let workbench = Arc::new(TrackedWorkbench::new());
    let (repository, _local) =
        tracked_repository(directory.path(), &workbench, &WorkbenchWatch::new());
    let workspace = WorkspaceId::new("workspace-a");
    repository.set_workspace(Some(&workspace));
    assert!(workbench.wait_subscribe(&workspace));
    assert!(workbench.wait_for(|state| {
        state
            .calls
            .iter()
            .filter(|call| matches!(call, TrackedCall::Get(id) if *id == workspace))
            .count()
            >= 2
    }));

    repository.set_workspace(Some(&workspace));
    std::thread::sleep(std::time::Duration::from_millis(200));

    assert_eq!(
        workbench.count(|call| matches!(call, TrackedCall::Subscribe(id) if *id == workspace)),
        1,
        "同じ Workspace では購読を再開しない: {:?}",
        workbench.calls()
    );
    assert_eq!(
        workbench.count(|call| matches!(call, TrackedCall::Get(id) if *id == workspace)),
        2,
        "同じ Workspace では open もし直さない: {:?}",
        workbench.calls()
    );
}
