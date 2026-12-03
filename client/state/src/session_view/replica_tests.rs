use super::*;
use protocol_types::editor_core::WorkspaceId;
use protocol_types::workbench::WorkspaceView;

fn view(active: &str) -> WorkspaceView {
    WorkspaceView {
        open_documents: vec![protocol_types::workbench::WorkspaceDocumentView {
            document_id: Some(protocol_types::editor_core::DocumentId::new(active)),
            ..Default::default()
        }],
        active_path: None,
        active_document_id: Some(protocol_types::editor_core::DocumentId::new(active)),
    }
}

fn active(view: &WorkspaceView) -> Option<&str> {
    view.active_document_id.as_ref().map(|id| id.as_str())
}

#[test]
fn snapshot_is_applied_then_deltas_replace_it() {
    let mut session = SessionViewReplica::new(SessionViewWatch::new());
    let workspace = WorkspaceId::new("workspace-1");
    session.subscribe_snapshot(workspace.clone(), 1, Some(view("document-a")));
    let (sequence, revision, applied) = session
        .watch()
        .take_if_changed(&workspace, 0)
        .expect("snapshot が適用できる");
    assert_eq!(revision, 1);
    assert_eq!(active(&applied), Some("document-a"));

    session.apply_event(&workspace, 2, Some(view("document-b")));
    let (_, revision, applied) = session
        .watch()
        .take_if_changed(&workspace, sequence)
        .expect("delta が適用できる");
    assert_eq!(revision, 2);
    assert_eq!(active(&applied), Some("document-b"));
}

#[test]
fn own_revision_and_older_events_are_not_reapplied() {
    let mut session = SessionViewReplica::new(SessionViewWatch::new());
    let workspace = WorkspaceId::new("workspace-1");
    session.subscribe_snapshot(workspace.clone(), 0, None);
    // 自分の送信が revision 3 で受理された。
    session.accept_local(3);
    // 同じ revision と古い revision の event は適用しない。自己ループを作らない。
    session.apply_event(&workspace, 3, Some(view("document-a")));
    session.apply_event(&workspace, 2, Some(view("document-b")));
    assert!(session.watch().take_if_changed(&workspace, 0).is_none());

    // 新しい revision だけが適用される。
    session.apply_event(&workspace, 4, Some(view("document-c")));
    let (_, revision, applied) = session
        .watch()
        .take_if_changed(&workspace, 0)
        .expect("新しい revision を適用する");
    assert_eq!(revision, 4);
    assert_eq!(active(&applied), Some("document-c"));
}

#[test]
fn null_view_events_advance_revision_without_applying() {
    let mut session = SessionViewReplica::new(SessionViewWatch::new());
    let workspace = WorkspaceId::new("workspace-1");
    session.subscribe_snapshot(workspace.clone(), 1, Some(view("document-a")));
    let (last, _, _) = session.watch().take_if_changed(&workspace, 0).unwrap();
    // 権限で伏せられた event は連番だけ進む。
    session.apply_event(&workspace, 2, None);
    assert!(session.watch().take_if_changed(&workspace, last).is_none());
    // 連番は進んでいるため、同じ revision の内容付き event は適用しない。
    session.apply_event(&workspace, 2, Some(view("document-b")));
    assert!(session.watch().take_if_changed(&workspace, last).is_none());
    session.apply_event(&workspace, 3, Some(view("document-c")));
    let (_, revision, applied) = session.watch().take_if_changed(&workspace, last).unwrap();
    assert_eq!(revision, 3);
    assert_eq!(active(&applied), Some("document-c"));
}

#[test]
fn empty_snapshot_marks_the_workspace_synced_without_a_view() {
    let mut session = SessionViewReplica::new(SessionViewWatch::new());
    let workspace = WorkspaceId::new("workspace-1");
    session.subscribe_snapshot(workspace.clone(), 0, None);
    assert!(session.watch().is_synced(&workspace));
    assert!(session.watch().take_if_changed(&workspace, 0).is_none());
}

#[test]
fn events_before_subscription_are_ignored() {
    let mut session = SessionViewReplica::new(SessionViewWatch::new());
    let workspace = WorkspaceId::new("workspace-1");
    session.apply_event(&workspace, 5, Some(view("document-a")));
    assert!(session.watch().take_if_changed(&workspace, 0).is_none());
}

#[test]
fn reset_marks_the_view_stale_and_stops_applying_events() {
    let mut session = SessionViewReplica::new(SessionViewWatch::new());
    let workspace = WorkspaceId::new("workspace-1");
    session.subscribe_snapshot(workspace.clone(), 1, Some(view("document-a")));
    assert!(!session.watch().is_stale());
    session.reset();
    assert!(session.workspace().is_none());
    assert!(session.watch().is_stale());
    // 解除後の event は適用しない。
    session.apply_event(&workspace, 2, Some(view("document-b")));
    let (_, revision, _) = session.watch().take_if_changed(&workspace, 0).unwrap();
    assert_eq!(revision, 1);
}

#[test]
fn another_workspace_event_is_ignored_while_subscribed() {
    let mut session = SessionViewReplica::new(SessionViewWatch::new());
    let workspace = WorkspaceId::new("workspace-1");
    session.subscribe_snapshot(workspace.clone(), 0, None);
    let other = WorkspaceId::new("workspace-2");
    session.apply_event(&other, 9, Some(view("document-a")));
    assert!(session.watch().take_if_changed(&other, 0).is_none());
    assert!(session.watch().take_if_changed(&workspace, 0).is_none());
}

/// Host は受理した view を、応答より先に event として配り得る。
/// 送信前に記録した自分の値と一致する event は、応答の前後を問わず適用しない。
#[test]
fn own_echo_is_not_applied_whether_it_arrives_before_or_after_the_response() {
    for response_first in [true, false] {
        let mut session = SessionViewReplica::new(SessionViewWatch::new());
        let workspace = WorkspaceId::new("workspace-1");
        session.subscribe_snapshot(workspace.clone(), 0, None);

        // publish と同じ順序で、送信より前に自分の値を記録する。
        let local = view("document-a");
        session.begin_local(&local);
        if response_first {
            session.accept_local(1);
            session.apply_event(&workspace, 1, Some(local.clone()));
        } else {
            // 応答より先に自分の更新が event として戻る。
            session.apply_event(&workspace, 1, Some(local.clone()));
            session.accept_local(1);
        }
        assert!(
            session.watch().take_if_changed(&workspace, 0).is_none(),
            "自分の更新を再適用しました (response_first={response_first})"
        );

        // 別 Client の値は同じ経路で適用される。
        session.apply_event(&workspace, 2, Some(view("document-b")));
        let (_, revision, applied) = session
            .watch()
            .take_if_changed(&workspace, 0)
            .expect("他人の更新は適用する");
        assert_eq!(revision, 2);
        assert_eq!(active(&applied), Some("document-b"));
    }
}

#[test]
fn a_failed_send_stops_suppressing_later_events() {
    let mut session = SessionViewReplica::new(SessionViewWatch::new());
    let workspace = WorkspaceId::new("workspace-1");
    session.subscribe_snapshot(workspace.clone(), 0, None);
    session.begin_local(&view("document-a"));
    // 送信できなかったので記録を捨てる。
    session.abort_local();
    // 同じ内容が他 Client から届いた場合は適用する。
    session.apply_event(&workspace, 1, Some(view("document-a")));
    assert!(
        session.watch().take_if_changed(&workspace, 0).is_some(),
        "送信に失敗した値を他人の更新として捨てました"
    );
}

/// 応答待ちが重なっても、各送信の echo を自分の更新として扱う。
/// 応答は送信順に返るため、pending は先頭から消費する必要がある。
#[test]
fn overlapping_sends_keep_their_own_echoes() {
    let mut session = SessionViewReplica::new(SessionViewWatch::new());
    let workspace = WorkspaceId::new("workspace-1");
    session.subscribe_snapshot(workspace.clone(), 0, None);
    // A を送信し、応答前に B を送信する。
    let first = view("document-a");
    let second = view("document-b");
    session.begin_local(&first);
    session.begin_local(&second);
    // A の応答が受理される。記録は先頭（A）から消える。
    session.accept_local(1);
    // A の echo と B の echo はどちらも自分の更新として捨てる。
    session.apply_event(&workspace, 1, Some(first.clone()));
    session.apply_event(&workspace, 2, Some(second.clone()));
    assert!(
        session.watch().take_if_changed(&workspace, 0).is_none(),
        "応答待ちが重なった送信の echo を再適用しました"
    );
    // 他人の更新は適用する。
    session.apply_event(&workspace, 3, Some(view("document-c")));
    assert!(session.watch().take_if_changed(&workspace, 0).is_some());
}

/// echo が応答より先に届いても、後続の送信の記録を巻き込んで消さない。
/// A の echo → A の応答 → B の echo の順で、B の echo を再適用しない。
#[test]
fn an_echo_before_the_response_does_not_consume_the_next_send() {
    let mut session = SessionViewReplica::new(SessionViewWatch::new());
    let workspace = WorkspaceId::new("workspace-1");
    session.subscribe_snapshot(workspace.clone(), 0, None);
    let first = view("document-a");
    let second = view("document-b");
    session.begin_local(&first);
    session.begin_local(&second);
    // A の echo が A の応答より先に届く。ここで記録を消費してはいけない。
    session.apply_event(&workspace, 1, Some(first.clone()));
    // A の応答で先頭（A）だけが消える。
    session.accept_local(1);
    // B の echo は自分の更新として捨てる。
    session.apply_event(&workspace, 2, Some(second.clone()));
    assert!(
        session.watch().take_if_changed(&workspace, 0).is_none(),
        "echo を先に受けた送信の応答で、次の送信の記録を消しました"
    );
    // 他人の更新は適用する。
    session.apply_event(&workspace, 3, Some(view("document-c")));
    assert!(session.watch().take_if_changed(&workspace, 0).is_some());
}

/// 応答待ちが上限を超えて積み重なっても、先頭の記録を切り捨てない。
///
/// 切り捨てると、消えた送信の echo を自分の更新と判定できず、共有 view として
/// 再適用してしまう。さらにその応答が次の送信の記録を先頭から消費するため、
/// 後続の echo も判定できなくなる。
#[test]
fn many_pending_sends_are_not_dropped() {
    let mut session = SessionViewReplica::new(SessionViewWatch::new());
    let workspace = WorkspaceId::new("workspace-1");
    session.subscribe_snapshot(workspace.clone(), 0, None);
    let first = view("document-a");
    // 応答を待たずに十分多くの送信を積む。上限を超える件数にする。
    session.begin_local(&first);
    for index in 1..40 {
        session.begin_local(&view(&format!("document-{index}")));
    }

    // 最初の送信の echo が、その応答より先に届く。
    session.apply_event(&workspace, 1, Some(first.clone()));
    assert!(
        session.watch().take_if_changed(&workspace, 0).is_none(),
        "応答待ちの記録を切り捨てたため、自分の echo を再適用しました"
    );

    // 応答で先頭（最初の送信）だけが消える。
    session.accept_local(1);
    // 2 番目の送信の echo も自分の更新として捨てる。
    session.apply_event(&workspace, 2, Some(view("document-1")));
    assert!(
        session.watch().take_if_changed(&workspace, 0).is_none(),
        "先の送信の応答が、次の送信の記録を消しました"
    );
}

/// 応答を待たずに次の送信が積み重なっても、先の送信の event を捨てない。
#[test]
fn a_pending_send_is_kept_when_the_next_send_starts() {
    let mut session = SessionViewReplica::new(SessionViewWatch::new());
    let workspace = WorkspaceId::new("workspace-1");
    session.subscribe_snapshot(workspace.clone(), 0, None);
    // A を送信し、応答前に B を送信する。
    let first = view("document-a");
    let second = view("document-b");
    session.begin_local(&first);
    session.begin_local(&second);
    // 応答より先に A の event が戻っても、自分の更新として捨てる。
    session.apply_event(&workspace, 1, Some(first.clone()));
    assert!(
        session.watch().take_if_changed(&workspace, 0).is_none(),
        "先の送信を自分の更新として扱いませんでした"
    );
    // B の応答より先に B の event も捨てる。
    session.apply_event(&workspace, 2, Some(second.clone()));
    assert!(session.watch().take_if_changed(&workspace, 0).is_none());
    // 他 Client の値は適用する。
    session.apply_event(&workspace, 3, Some(view("document-c")));
    assert!(session.watch().take_if_changed(&workspace, 0).is_some());
}

#[test]
fn an_older_snapshot_does_not_rewind_the_applied_view() {
    let mut session = SessionViewReplica::new(SessionViewWatch::new());
    let workspace = WorkspaceId::new("workspace-1");
    session.subscribe_snapshot(workspace.clone(), 2, Some(view("document-b")));
    let (last, _, _) = session.watch().take_if_changed(&workspace, 0).unwrap();
    // 再接続前の古い snapshot が遅れて届いても巻き戻さない。
    session.subscribe_snapshot(workspace.clone(), 1, Some(view("document-a")));
    assert!(session.watch().take_if_changed(&workspace, last).is_none());

    // 新しい snapshot は適用する。
    session.subscribe_snapshot(workspace.clone(), 3, Some(view("document-c")));
    let (_, revision, _) = session.watch().take_if_changed(&workspace, last).unwrap();
    assert_eq!(revision, 3);
}

/// 一度適用した view は再提示しない。UI は「適用できた時だけ」再確認するため、
/// これが崩れると終わらない背景ループになる。
#[test]
fn an_applied_view_is_not_offered_again() {
    let mut session = SessionViewReplica::new(SessionViewWatch::new());
    let workspace = WorkspaceId::new("workspace-1");
    session.subscribe_snapshot(workspace.clone(), 1, Some(view("document-a")));
    let (sequence, _, _) = session
        .watch()
        .take_if_changed(&workspace, 0)
        .expect("最初は適用できる");
    for _ in 0..3 {
        assert!(
            session
                .watch()
                .take_if_changed(&workspace, sequence)
                .is_none(),
            "適用済みの view を繰り返し返しました"
        );
    }
}

/// snapshot の受信で、送信待ちの記録を消費しない。
#[test]
fn a_snapshot_does_not_consume_a_pending_send() {
    let mut session = SessionViewReplica::new(SessionViewWatch::new());
    let workspace = WorkspaceId::new("workspace-1");
    session.subscribe_snapshot(workspace.clone(), 1, None);
    // 再同期の応答待ちに A を送信する。
    let local = view("document-a");
    session.begin_local(&local);
    // snapshot が同じ revision で返ってきても pending は残る。
    session.subscribe_snapshot(workspace.clone(), 1, None);
    // 応答より先に A の event が届いても、自分の更新として捨てる。
    session.apply_event(&workspace, 2, Some(local.clone()));
    assert!(
        session.watch().take_if_changed(&workspace, 0).is_none(),
        "snapshot の受理で送信待ちの記録を消しました"
    );
}

#[test]
fn reset_requires_a_new_snapshot_before_publishing() {
    let mut session = SessionViewReplica::new(SessionViewWatch::new());
    let workspace = WorkspaceId::new("workspace-1");
    session.subscribe_snapshot(workspace.clone(), 1, Some(view("document-a")));
    assert!(session.watch().is_synced(&workspace));
    session.reset();
    // 購読解除後は、再購読の snapshot を確認するまで送信しない。
    assert!(!session.watch().is_synced(&workspace));
    session.subscribe_snapshot(workspace.clone(), 2, None);
    assert!(session.watch().is_synced(&workspace));
}
