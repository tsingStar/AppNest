use appnest_core::installation::{InstallOutcome, InstallSession};
use appnest_core::monitor::{ChangeKind, FileStamp, Observation};

use std::collections::BTreeMap;
use std::env;
use std::path::PathBuf;
use std::time::{Duration, UNIX_EPOCH};

fn root() -> PathBuf {
    env::temp_dir().join("synthetic")
}

fn stamp(bytes: u64, secs: u64) -> FileStamp {
    FileStamp {
        bytes,
        modified: Some(UNIX_EPOCH + Duration::from_secs(secs)),
    }
}

fn obs(entries: &[(&str, FileStamp)]) -> Observation {
    let mut files = BTreeMap::new();
    for (name, stamp) in entries {
        files.insert(PathBuf::from(name), stamp.clone());
    }
    Observation { root: root(), files }
}

#[test]
fn begin_pending_unbound_then_complete_binds_registration() {
    let mut session =
        InstallSession::begin("op-1", None, 100, obs(&[("a.txt", stamp(1, 10))])).unwrap();
    assert!(session.registration_id.is_none());
    assert_eq!(session.status(), "pending");
    assert!(matches!(session.outcome, InstallOutcome::Pending));

    let after = obs(&[("a.txt", stamp(2, 20)), ("b.txt", stamp(3, 30))]);
    session
        .complete(200, after.clone(), Some("hkcu/64/test"))
        .unwrap();
    assert_eq!(session.status(), "completed");
    assert_eq!(session.registration_id.as_deref(), Some("hkcu/64/test"));
    match &session.outcome {
        InstallOutcome::Completed {
            finished_unix,
            after: recorded,
            changes,
        } => {
            assert_eq!(*finished_unix, 200);
            assert_eq!(recorded, &after);
            assert_eq!(changes.len(), 2);
            assert_eq!(changes[0].relative, PathBuf::from("a.txt"));
            assert_eq!(changes[0].kind, ChangeKind::MetadataChanged);
            assert_eq!(changes[1].relative, PathBuf::from("b.txt"));
            assert_eq!(changes[1].kind, ChangeKind::Created);
        }
        other => panic!("expected completed outcome, got {:?}", other),
    }
    session.validate().unwrap();

    let snapshot = session.clone();
    assert!(session.complete(300, after, None).is_err());
    assert_eq!(session, snapshot);
}

#[test]
fn conflicting_completions_fail_without_mutation() {
    let mut session = InstallSession::begin(
        "op-2",
        Some("hkcu/64/test"),
        100,
        obs(&[("a.txt", stamp(1, 10))]),
    )
    .unwrap();
    let snapshot = session.clone();
    let after = obs(&[("a.txt", stamp(2, 20))]);

    let mut foreign_root = after.clone();
    foreign_root.root = root().join("nested");
    assert!(session.complete(200, foreign_root, None).is_err());
    assert_eq!(session, snapshot);

    assert!(session.complete(50, after.clone(), None).is_err());
    assert_eq!(session, snapshot);

    assert!(session
        .complete(200, after.clone(), Some("hklm/32/other"))
        .is_err());
    assert_eq!(session, snapshot);

    assert!(session
        .complete(200, after.clone(), Some("HKCU/64/test"))
        .is_err());
    assert_eq!(session, snapshot);

    session.complete(200, after, None).unwrap();
    assert_eq!(session.registration_id.as_deref(), Some("hkcu/64/test"));
    session.validate().unwrap();
}

#[test]
fn fail_and_cancel_are_terminal_with_validated_reason_and_time() {
    let baseline = obs(&[("a.txt", stamp(1, 10))]);

    let mut failed = InstallSession::begin("op-fail", None, 100, baseline.clone()).unwrap();
    let pending = failed.clone();
    assert!(failed.fail(50, "boom").is_err());
    assert_eq!(failed, pending);
    assert!(failed.fail(200, "   ").is_err());
    assert_eq!(failed, pending);
    assert!(failed.fail(200, &"x".repeat(513)).is_err());
    assert_eq!(failed, pending);

    failed.fail(200, "disk gone").unwrap();
    assert_eq!(failed.status(), "failed");
    match &failed.outcome {
        InstallOutcome::Failed {
            finished_unix,
            reason,
        } => {
            assert_eq!(*finished_unix, 200);
            assert_eq!(reason, "disk gone");
        }
        other => panic!("expected failed outcome, got {:?}", other),
    }
    failed.validate().unwrap();

    let failed_snapshot = failed.clone();
    assert!(failed.fail(300, "again").is_err());
    assert!(failed.cancel(300, "later").is_err());
    assert!(failed.complete(300, obs(&[]), None).is_err());
    assert_eq!(failed, failed_snapshot);

    let mut cancelled = InstallSession::begin("op-cancel", None, 100, baseline).unwrap();
    let pending = cancelled.clone();
    assert!(cancelled.cancel(99, "early").is_err());
    assert_eq!(cancelled, pending);
    assert!(cancelled.cancel(100, "").is_err());
    assert_eq!(cancelled, pending);

    cancelled.cancel(100, "user aborted").unwrap();
    assert_eq!(cancelled.status(), "cancelled");
    match &cancelled.outcome {
        InstallOutcome::Cancelled {
            finished_unix,
            reason,
        } => {
            assert_eq!(*finished_unix, 100);
            assert_eq!(reason, "user aborted");
        }
        other => panic!("expected cancelled outcome, got {:?}", other),
    }
    cancelled.validate().unwrap();

    let cancelled_snapshot = cancelled.clone();
    assert!(cancelled.cancel(200, "twice").is_err());
    assert!(cancelled.fail(200, "nope").is_err());
    assert!(cancelled.complete(200, obs(&[]), None).is_err());
    assert_eq!(cancelled, cancelled_snapshot);
}

#[test]
fn durable_install_observation_transitions() {
    use appnest_core::storage::Store;
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("audit.sqlite");
    let baseline = obs(&[("a.txt", stamp(1, 10))]);
    let pending = {
        let store = Store::open_path(&db).unwrap();
        let pending = store.begin_install_observation("audit-1", None, 100, baseline.clone()).unwrap();
        assert!(store.begin_install_observation("audit-1", None, 101, obs(&[])).is_err());
        store.begin_install_observation("audit-fail", None, 100, baseline.clone()).unwrap();
        store.begin_install_observation("audit-cancel", None, 100, baseline.clone()).unwrap();
        pending
    };
    let after = obs(&[("a.txt", stamp(2, 20)), ("b.txt", stamp(3, 30))]);
    let (completed, failed, cancelled) = {
        let mut store = Store::open_path(&db).unwrap();
        assert_eq!(store.installation_observation("audit-1").unwrap(), Some(pending.clone()));
        let mut wrong = after.clone();
        wrong.root = wrong.root.join("other");
        assert!(store.complete_install_observation("audit-1", 200, wrong, None).is_err());
        assert_eq!(store.installation_observation("audit-1").unwrap(), Some(pending));
        let completed = store.complete_install_observation("audit-1", 200, after, Some("hkcu/64/test")).unwrap();
        assert!(store.fail_install_observation("audit-1", 201, "late").is_err());
        assert!(store.complete_install_observation("missing", 200, obs(&[]), None).is_err());
        let failed = store.fail_install_observation("audit-fail", 200, "scan failed").unwrap();
        let cancelled = store.cancel_install_observation("audit-cancel", 200, "cancelled").unwrap();
        (completed, failed, cancelled)
    };
    let store = Store::open_path(&db).unwrap();
    assert_eq!(store.installation_observation("audit-1").unwrap(), Some(completed));
    assert_eq!(store.installation_observation("audit-fail").unwrap(), Some(failed));
    assert_eq!(store.installation_observation("audit-cancel").unwrap(), Some(cancelled));
    assert_eq!(store.installation_observation("missing").unwrap(), None);
}

#[test]
fn inconsistent_audit_record_is_rejected() {
    use appnest_core::storage::Store;
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("inconsistent.sqlite");
    let mut session = {
        let mut store = Store::open_path(&path).unwrap();
        store.begin_install_observation("op-check", None, 10, obs(&[("a.txt", stamp(1, 1))])).unwrap();
        store.complete_install_observation("op-check", 20, obs(&[("a.txt", stamp(2, 2))]), None).unwrap()
    };
    if let InstallOutcome::Completed { changes, .. } = &mut session.outcome {
        changes.clear();
    } else { panic!("expected completed session"); }
    assert!(session.validate().is_err());
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute("UPDATE install_observations SET record=?1 WHERE operation_id='op-check'", [serde_json::to_string(&session).unwrap()]).unwrap();
    }
    let store = Store::open_path(&path).unwrap();
    assert!(store.installation_observation("op-check").is_err());
}
#[test]
fn explicit_scope_observation_flow() {
    use appnest_core::installation_flow::{begin_observation, finish_observation, ObservationScope};
    use appnest_core::storage::Store;
    use std::fs;
    let temp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temp.path()).unwrap();
    let selected = root.join("selected");
    let other = root.join("other");
    fs::create_dir(&selected).unwrap();
    fs::create_dir(&other).unwrap();
    fs::write(selected.join("a.txt"), b"a").unwrap();
    let scope = ObservationScope::from_explicit_root(&selected, 16).unwrap();
    let other_scope = ObservationScope::from_explicit_root(&other, 16).unwrap();
    let mut store = Store::open(rusqlite::Connection::open_in_memory().unwrap()).unwrap();
    let pending = begin_observation(&store, &scope, "flow-1", None, 100).unwrap();
    assert_eq!(pending.status(), "pending");
    assert!(begin_observation(&store, &scope, "flow-1", None, 101).is_err());
    assert!(finish_observation(&mut store, &other_scope, "flow-1", None, 200).is_err());
    assert_eq!(store.installation_observation("flow-1").unwrap(), Some(pending));
    fs::write(selected.join("a.txt"), b"longer").unwrap();
    fs::write(selected.join("b.txt"), b"new").unwrap();
    let completed = finish_observation(&mut store, &scope, "flow-1", Some("hkcu/64/test"), 200).unwrap();
    assert_eq!(completed.status(), "completed");
    if let InstallOutcome::Completed { changes, .. } = &completed.outcome {
        assert_eq!(changes.len(), 2);
    } else { panic!("expected completed observation"); }
    assert!(finish_observation(&mut store, &scope, "flow-1", None, 201).is_err());
    assert_eq!(store.installation_observation("flow-1").unwrap(), Some(completed));
}
#[test]
fn scope_scan_failure_is_recorded_without_partial_changes() {
    use appnest_core::installation_flow::{begin_observation, finish_observation, ObservationScope, MAX_OBSERVATION_ENTRIES};
    use appnest_core::storage::Store;
    use std::fs;
    let temp = tempfile::tempdir().unwrap();
    let root = fs::canonicalize(temp.path()).unwrap();
    assert!(ObservationScope::from_explicit_root(&root, 0).is_err());
    assert!(ObservationScope::from_explicit_root(&root, MAX_OBSERVATION_ENTRIES + 1).is_err());
    fs::write(root.join("a.txt"), b"a").unwrap();
    let scope = ObservationScope::from_explicit_root(&root, 1).unwrap();
    let mut store = Store::open(rusqlite::Connection::open_in_memory().unwrap()).unwrap();
    begin_observation(&store, &scope, "flow-fail", None, 10).unwrap();
    fs::write(root.join("b.txt"), b"b").unwrap();
    let failed = finish_observation(&mut store, &scope, "flow-fail", None, 20).unwrap();
    assert!(matches!(&failed.outcome, InstallOutcome::Failed { reason, .. } if reason.contains("cap")));
    assert_eq!(store.installation_observation("flow-fail").unwrap(), Some(failed));
    assert!(begin_observation(&store, &scope, "baseline-fail", None, 30).is_err());
    assert_eq!(store.installation_observation("baseline-fail").unwrap(), None);
}
#[test]
fn observation_history_summaries_are_bounded_and_ordered() {
    use appnest_core::storage::Store;
    let mut store = Store::open(rusqlite::Connection::open_in_memory().unwrap()).unwrap();
    store.begin_install_observation("summary-1", None, 1, obs(&[("a", stamp(1, 1))])).unwrap();
    store.complete_install_observation("summary-1", 2, obs(&[("a", stamp(2, 2)), ("b", stamp(3, 3))]), None).unwrap();
    store.begin_install_observation("summary-2", None, 3, obs(&[])).unwrap();
    store.fail_install_observation("summary-2", 4, "test failure").unwrap();
    assert!(store.recent_install_observations(0).is_err());
    assert!(store.recent_install_observations(101).is_err());
    let records = store.recent_install_observations(2).unwrap();
    assert_eq!(records[0].operation_id, "summary-2");
    assert_eq!(records[0].status, "failed");
    assert_eq!(records[0].reason.as_deref(), Some("test failure"));
    assert_eq!((records[0].created, records[0].metadata_changed, records[0].missing), (0,0,0));
    assert_eq!(records[1].operation_id, "summary-1");
    assert_eq!((records[1].created, records[1].metadata_changed, records[1].missing), (1,1,0));
    assert_eq!(store.recent_install_observations(1).unwrap().len(), 1);
}


#[test]
fn durable_installer_launch_audit() {
    use appnest_core::installer::LaunchOutcome;
    use appnest_core::storage::Store;
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("launch.sqlite");
    let sha = "a".repeat(64);
    let (exited, failed) = {
        let mut store = Store::open_path(&db).unwrap();
        for id in ["launch-one", "launch-fail", "terminal"] {
            store.begin_install_observation(id, None, 100, obs(&[])).unwrap();
        }
        store.cancel_install_observation("terminal", 101, "cancelled").unwrap();
        assert!(store.prepare_installer_launch("unknown", "test.exe", 64, &sha, 110).is_err());
        assert!(store.prepare_installer_launch("terminal", "test.exe", 64, &sha, 110).is_err());
        assert!(store.prepare_installer_launch("launch-one", "test.exe", 64, &sha, 99).is_err());
        assert!(store.prepare_installer_launch("launch-one", "test.exe", 64, "invalid", 110).is_err());
        let prepared = store.prepare_installer_launch("launch-one", "test.exe", 64, &sha, 110).unwrap();
        assert!(matches!(prepared.outcome, LaunchOutcome::Prepared));
        assert!(store.prepare_installer_launch("launch-one", "test.exe", 64, &sha, 111).is_err());
        assert!(store.record_installer_started("launch-one", 0, 111).is_err());
        let running = store.record_installer_started("launch-one", 23, 111).unwrap();
        assert!(matches!(running.outcome, LaunchOutcome::Running { pid: 23, started_unix: 111 }));
        assert!(store.record_installer_started("launch-one", 24, 112).is_err());
        assert!(store.record_installer_launch_failure("launch-one", 112, "wrong").is_err());
        assert!(store.record_installer_exit("launch-one", 110, Some(7), false).is_err());
        assert!(store.record_installer_exit("launch-one", 112, Some(7), true).is_err());
        assert_eq!(store.installer_launch("launch-one").unwrap(), Some(running));
        let exited = store.record_installer_exit("launch-one", 113, Some(7), false).unwrap();
        assert!(matches!(exited.outcome, LaunchOutcome::Exited { pid: 23, exit_code: Some(7), succeeded: false, .. }));
        store.prepare_installer_launch("launch-fail", "test.exe", 64, &sha, 110).unwrap();
        let failed = store.record_installer_launch_failure("launch-fail", 111, "fixture failure").unwrap();
        assert!(matches!(&failed.outcome, LaunchOutcome::LaunchFailed { reason, .. } if reason == "fixture failure"));
        assert!(store.record_installer_started("launch-fail", 23, 112).is_err());
        assert!(store.record_installer_launch_failure("launch-fail", 112, "again").is_err());
        (exited, failed)
    };
    let store = Store::open_path(&db).unwrap();
    assert_eq!(store.installer_launch("launch-one").unwrap(), Some(exited));
    assert_eq!(store.installer_launch("launch-fail").unwrap(), Some(failed));
    assert_eq!(store.installer_launch("unknown").unwrap(), None);
}

#[test]
fn durable_registration_evidence() {
    use appnest_core::inventory::{App, Report};
    use appnest_core::registration_observation::{diff_evidence, RegistryChangeKind, RegistryEvidence};
    use appnest_core::storage::Store;
    let evidence = |version: &str| RegistryEvidence::from_raw_report(&Report {
        apps: vec![App {
            name: "Fixture".into(), version: version.into(), sources: vec!["HKCU/64/Fixture".into()],
            ..Default::default()
        }],
        warnings: vec![],
    }, 10).unwrap();
    let before = evidence("1.0");
    let after = evidence("2.0");
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("registration.sqlite");
    {
        let mut store = Store::open_path(&db).unwrap();
        for id in ["reg-one", "reg-cancel", "reg-terminal", "reg-corrupt"] {
            store.begin_install_observation(id, None, 100, obs(&[])).unwrap();
        }
        store.cancel_install_observation("reg-terminal", 101, "cancelled").unwrap();
        assert!(store.record_registration_baseline("unknown", 110, before.clone()).is_err());
        assert!(store.record_registration_baseline("reg-terminal", 110, before.clone()).is_err());
        assert!(store.record_registration_baseline("reg-one", 99, before.clone()).is_err());
        assert!(store.record_registration_after("reg-one", 110, after.clone()).is_err());
        store.record_registration_baseline("reg-one", 110, before.clone()).unwrap();
        assert!(store.record_registration_baseline("reg-one", 111, after.clone()).is_err());
        assert!(store.record_registration_after("reg-one", 109, after.clone()).is_err());
        store.record_registration_after("reg-one", 120, after.clone()).unwrap();
        assert!(store.record_registration_after("reg-one", 121, before.clone()).is_err());
        assert!(store.complete_install_observation("reg-one", 119, obs(&[]), None).is_err());
        store.complete_install_observation("reg-one", 130, obs(&[]), None).unwrap();
        store.record_registration_baseline("reg-cancel", 110, before.clone()).unwrap();
        store.cancel_install_observation("reg-cancel", 120, "cancelled").unwrap();
        assert!(store.record_registration_after("reg-cancel", 121, after.clone()).is_err());
        store.record_registration_baseline("reg-corrupt", 110, before.clone()).unwrap();
    }
    let store = Store::open_path(&db).unwrap();
    let actual = store.registration_evidence("reg-one").unwrap().unwrap();
    assert_eq!(actual, (110, before.clone(), Some((120, after.clone()))));
    let changes = diff_evidence(&actual.1, &actual.2.unwrap().1).unwrap();
    assert_eq!(changes.len(), 1);
    assert_eq!(changes[0].kind, RegistryChangeKind::Changed);
    assert_eq!(store.registration_evidence("reg-cancel").unwrap(), Some((110, before, None)));
    assert!(store.registration_evidence("unknown").unwrap().is_none());
    drop(store);
    let conn = rusqlite::Connection::open(&db).unwrap();
    conn.execute("UPDATE install_registration_evidence SET baseline='invalid' WHERE operation_id='reg-corrupt'", []).unwrap();
    drop(conn);
    assert!(Store::open_path(&db).unwrap().registration_evidence("reg-corrupt").is_err());
}
