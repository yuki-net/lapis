use super::*;
use client_runtime::client_adapter::fixture::{Fixture, plan};

fn group() -> WindowGroup {
    WindowGroup {
        layout: GroupLayout::new(),
        members: HashMap::new(),
        latest: None,
        closing: false,
        synchronization_required: false,
        locale: Default::default(),
        status: String::new(),
    }
}

#[test]
fn partial_close_reconciles_root_and_detached_without_reopening_stale_tabs() {
    let fixture = Fixture::default();
    let mut client = fixture.client();
    let decisions = plan(&client);
    let mut group = group();
    let first = group.layout.add_window();
    let second = group.layout.add_window();
    client.document_owners.insert(decisions[1].0.clone(), first);
    client
        .document_owners
        .insert(decisions[2].0.clone(), second);
    let old = client.snapshot().unwrap();
    group.reconcile(old.clone(), true);
    fixture.0.lock().unwrap().fail_close = Some(decisions[2].0.clone());
    let report = client.close_documents(&decisions, Fixture::view());
    assert_eq!(report.close.unwrap_err().progress.closed.len(), 2);
    group.reconcile(report.snapshot, true);
    assert!(group.documents(ROOT_HOST).is_empty());
    assert!(group.documents(first).is_empty());
    assert_eq!(group.documents(second), vec![decisions[2].0.clone()]);
    assert_eq!(group.layout.windows.len(), 3);
    assert_eq!(group.latest.as_ref().unwrap().document_owners.len(), 1);
    assert!(!group.reconcile(old, true));
    assert_eq!(group.layout.tabs.len(), 1);
    fixture.0.lock().unwrap().fail_close = None;
    let report = client.close_documents(&plan(&client), Fixture::view());
    assert!(report.close.is_ok());
    group.reconcile(report.snapshot, true);
    assert!(group.layout.tabs.is_empty());
    assert_eq!(fixture.0.lock().unwrap().closed.len(), 3);
}

#[test]
fn group_a_success_and_b_failure_keep_each_actual_membership_and_recover() {
    let a = Fixture::default();
    let b = Fixture::default();
    let mut ca = a.client();
    let mut cb = b.client();
    let mut ga = group();
    let mut gb = group();
    ga.reconcile(ca.snapshot().unwrap(), true);
    gb.reconcile(cb.snapshot().unwrap(), true);
    let da = plan(&ca);
    let db = plan(&cb);
    b.0.lock().unwrap().fail_close = Some(db[1].0.clone());
    let ra = ca.close_documents(&da, Fixture::view());
    let rb = cb.close_documents(&db, Fixture::view());
    assert!(ra.close.is_ok());
    assert_eq!(rb.close.unwrap_err().progress.closed.len(), 1);
    ga.reconcile(ra.snapshot, true);
    gb.reconcile(rb.snapshot, true);
    assert!(ga.layout.tabs.is_empty());
    assert_eq!(gb.layout.tabs.len(), 2);
    assert_eq!(ga.layout.windows.len(), 1);
    assert_eq!(gb.layout.windows.len(), 1);
    b.0.lock().unwrap().fail_attach = true;
    gb.reconcile(cb.reconcile_snapshot(), true);
    assert!(gb.synchronization_required);
    assert_eq!(gb.layout.tabs.len(), 2);
    b.0.lock().unwrap().fail_attach = false;
    gb.reconcile(cb.snapshot().unwrap(), true);
    assert!(!gb.synchronization_required);
    assert!(ga.layout.tabs.is_empty());
}

#[test]
fn delayed_snapshot_cannot_unlock_an_uncertain_worker_result() {
    let fixture = Fixture::default();
    let mut client = fixture.client();
    let mut group = group();
    group.reconcile(client.snapshot().unwrap(), true);
    let delayed = client.snapshot().unwrap();
    group.synchronization_required = true;
    group.reconcile(delayed, false);
    assert!(group.synchronization_required);
    group.reconcile(client.snapshot().unwrap(), true);
    assert!(!group.synchronization_required);
}
