use appnest_core::{inventory::*, storage::Store, *};
fn items() -> Vec<Resource> {
    use Ownership::*;
    [Exclusive, Shared, Unknown, UserData]
        .into_iter()
        .enumerate()
        .map(|(i, ownership)| Resource {
            kind: Kind::File,
            original: format!("路径{i}"),
            actual: None,
            ownership,
            bytes: if i == 0 { Some(42) } else { None },
        })
        .collect()
}
#[test]
fn protection() {
    let list = items();
    let p = snapshot::preview(&list);
    assert_eq!(
        (p.candidates, p.protected, p.known_bytes, p.unknown_sizes),
        (1, 3, 42, 3)
    );
    assert_eq!(
        uninstaller::review_candidates(&list).collect::<Vec<_>>(),
        vec![&list[0]]
    );
}
#[test]
fn isolation() {
    let store = Store::open(rusqlite::Connection::open_in_memory().unwrap()).unwrap();
    assert!(store.capture_metadata("a", 1).is_err());
    store.record("a", &items()).unwrap();
    let id = store.capture_metadata("a", 42).unwrap();
    store.record("a", &[]).unwrap();
    assert_eq!(store.resources("a").unwrap(), Some(vec![]));
    assert!(store.snapshot("b", id).is_err());
    assert_eq!(
        store.snapshot("a", id).unwrap(),
        snapshot::Manifest {
            app_id: "a".into(),
            captured_unix: 42,
            resources: items()
        }
    );
}
#[test]
fn history() {
    let store = Store::open(rusqlite::Connection::open_in_memory().unwrap()).unwrap();
    store.record("a", &items()).unwrap();
    let (a1, a2, a3, b1) = (
        store.capture_metadata("a", 10).unwrap(),
        store.capture_metadata("a", 30).unwrap(),
        store.capture_metadata("a", 30).unwrap(),
        {
            store.record("b", &items()).unwrap();
            store.capture_metadata("b", 99).unwrap()
        },
    );
    assert!(a1 < a2 && a2 < a3);
    assert_eq!(
        store.snapshot_history("a").unwrap(),
        vec![(a3, 30), (a2, 30), (a1, 10)]
    );
    assert_eq!(store.snapshot_history("b").unwrap(), vec![(b1, 99)]);
    assert!(store.snapshot_history("c").unwrap().is_empty());
    assert_eq!(store.snapshot("a", a1).unwrap().captured_unix, 10);
}

#[test]
fn merge_views() {
    let mut r = Report::default();
    for (src, path) in [
        ("HKCU/32/x", "C"),
        ("HKCU/64/x", "c"),
        ("HKLM/64/x", "c"),
        ("HKCU/64/x", "D"),
    ] {
        r.apps.push(App {
            name: "A".into(),
            location: path.into(),
            sources: vec![src.into()],
            ..Default::default()
        });
    }
    r.apps.push(App::default());
    r.normalize();
    assert_eq!(r.apps.len(), 3);
    assert_eq!(r.apps[0].sources.len(), 2);
}

#[test]
fn registration_identity_ignores_descriptive_fields() {
    let mut a = App {
        name: "A".into(),
        publisher: "P".into(),
        version: "1.0".into(),
        location: "C".into(),
        sources: vec!["HKCU/64/App".into()],
        ..Default::default()
    };
    let id = a.registration_id().unwrap();
    a.version = "2.0".into();
    a.name = "Renamed".into();
    a.publisher = "Q".into();
    a.location = "D".into();
    assert_eq!(a.registration_id().as_deref(), Some(id.as_str()));
    a.sources = vec!["hkcu/64/app".into()];
    assert_eq!(a.registration_id().as_deref(), Some(id.as_str()));
    assert_eq!(id, "hkcu/64/app");
}

#[test]
fn registration_identity_keeps_sources_distinct() {
    let id = |s: &str| {
        App {
            sources: vec![s.into()],
            ..Default::default()
        }
        .registration_id()
    };
    let mut ids = ["HKCU/32/x", "HKCU/64/x", "HKLM/64/x", "HKCU/64/y"]
        .into_iter()
        .map(|s| id(s).unwrap())
        .collect::<Vec<_>>();
    ids.sort();
    ids.dedup();
    assert_eq!(ids.len(), 4);
}

#[test]
fn registration_identity_is_order_independent() {
    let sources = ["HKLM/64/X", "HKCU/32/y", "HKCU/64/z"];
    let forward = App {
        sources: sources.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    }
    .registration_id();
    let mut reversed = sources;
    reversed.reverse();
    let backward = App {
        sources: reversed.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    }
    .registration_id();
    assert!(forward.is_some());
    assert_eq!(forward, backward);
}

#[test]
fn registration_identity_rejects_missing_or_invalid_sources() {
    let none = App::default();
    assert_eq!(none.registration_id(), None);
    for bad in ["", "HKCU", "HKCU/x", "HKCU/16/y", "HKCR/64/y", "HKCU/64/"] {
        let app = App {
            sources: vec![bad.into()],
            ..Default::default()
        };
        assert_eq!(app.registration_id(), None, "{bad}");
    }
    let mixed = App {
        sources: vec!["bad".into(), "HKCU/64/ok".into(), "".into()],
        ..Default::default()
    };
    assert_eq!(mixed.registration_id().as_deref(), Some("hkcu/64/ok"));
}

#[test]
fn serialized_registration_id_is_computed_and_nullable() {
    let app = App {
        name: "A".into(),
        publisher: "P".into(),
        version: "1.0".into(),
        location: "C".into(),
        kib: Some(42),
        sources: vec!["HKCU/64/App".into()],
    };
    let value = serde_json::to_value(&app).unwrap();
    assert_eq!(value["name"], "A");
    assert_eq!(value["publisher"], "P");
    assert_eq!(value["version"], "1.0");
    assert_eq!(value["location"], "C");
    assert_eq!(value["kib"], 42);
    assert_eq!(value["sources"], serde_json::json!(["HKCU/64/App"]));
    assert_eq!(value["registration_id"], "hkcu/64/app");
    assert_eq!(app.registration_id().as_deref(), Some("hkcu/64/app"));

    let none = serde_json::to_value(App::default()).unwrap();
    assert_eq!(none["registration_id"], serde_json::Value::Null);
    assert_eq!(none["kib"], serde_json::Value::Null);
    assert_eq!(none["sources"], serde_json::json!([]));
}

#[test]
fn reopen_database() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.sqlite");
    let open = || Store::open(rusqlite::Connection::open(&path).unwrap()).unwrap();
    let id = {
        let db = open();
        db.record("a", &items()).unwrap();
        db.capture_metadata("a", 100).unwrap()
    };
    let db = open();
    assert_eq!(db.resources("a").unwrap(), Some(items()));
    assert_eq!(db.snapshot("a", id).unwrap().resources, items());
}

#[test]
fn registered_capture_requires_unique_registration_id() {
    let mut store = Store::open(rusqlite::Connection::open_in_memory().unwrap()).unwrap();
    let mut report = Report::default();
    report.apps.push(App {
        name: "hkcu/64/by-name".into(),
        ..Default::default()
    });
    assert!(matches!(
        report.app_by_registration_id("hkcu/64/by-name"),
        Err(RegistrationLookupError::Missing)
    ));
    assert!(store
        .capture_registered(&report, "hkcu/64/by-name", 1)
        .is_err());

    report.apps.clear();
    report.apps.push(App {
        location: "C".into(),
        sources: vec!["HKCU/64/App".into()],
        ..Default::default()
    });
    report.apps.push(App {
        location: "D".into(),
        sources: vec!["HKCU/64/App".into()],
        ..Default::default()
    });
    assert!(matches!(
        report.app_by_registration_id("HKCU/64/App"),
        Err(RegistrationLookupError::Ambiguous)
    ));
    assert!(store
        .capture_registered(&report, "hkcu/64/app", 2)
        .is_err());
    assert_eq!(store.resources("hkcu/64/app").unwrap(), None);
    assert!(store.snapshot_history("hkcu/64/app").unwrap().is_empty());

    report.apps.clear();
    for (location, source) in [
        ("C", "HKCU/64/App"),
        ("D", "HKCU/64/App "),
        ("E", "HKCU/64/Äpp"),
    ] {
        report.apps.push(App {
            location: location.into(),
            sources: vec![source.into()],
            ..Default::default()
        });
    }
    assert_eq!(
        report
            .app_by_registration_id("hkcu/64/app")
            .unwrap()
            .location,
        "C"
    );
    assert_eq!(
        report
            .app_by_registration_id("hkcu/64/app ")
            .unwrap()
            .location,
        "D"
    );
    assert_eq!(
        report
            .app_by_registration_id("hkcu/64/äpp")
            .unwrap()
            .location,
        "E"
    );
}

#[test]
fn registered_capture_persists_only_unknown_clues() {
    let mut store = Store::open(rusqlite::Connection::open_in_memory().unwrap()).unwrap();
    let mut report = Report::default();
    report.apps.push(App {
        name: "Display Name Is Not Identity".into(),
        publisher: "P".into(),
        version: "1.0".into(),
        location: r"C:\Apps\Tool".into(),
        kib: Some(4096),
        sources: vec!["HKCU/64/Tool".into(), "HKLM/64/Shared".into()],
    });
    let app_id = report.apps[0].registration_id().unwrap();
    let snapshot_id = store.capture_registered(&report, &app_id, 123).unwrap();
    let stored = store.snapshot(&app_id, snapshot_id).unwrap();
    let expected = vec![
        Resource {
            kind: Kind::File,
            original: r"C:\Apps\Tool".into(),
            actual: None,
            ownership: Ownership::Unknown,
            bytes: None,
        },
        Resource {
            kind: Kind::Registry,
            original: "HKCU/64/Tool".into(),
            actual: None,
            ownership: Ownership::Unknown,
            bytes: None,
        },
        Resource {
            kind: Kind::Registry,
            original: "HKLM/64/Shared".into(),
            actual: None,
            ownership: Ownership::Unknown,
            bytes: None,
        },
    ];
    assert_eq!(stored.resources, expected);
    assert!(stored.resources.iter().all(|resource| {
        resource.ownership == Ownership::Unknown
            && resource.actual.is_none()
            && resource.bytes.is_none()
    }));
    assert_eq!(store.resources(&app_id).unwrap(), Some(expected));
}

#[test]
fn registered_capture_is_immutable_and_survives_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("registered.sqlite");
    let (first, second) = {
        let mut store = Store::open_path(&path).unwrap();
        let mut report = Report::default();
        report.apps.push(App {
            location: "C".into(),
            sources: vec!["HKCU/64/App".into()],
            ..Default::default()
        });
        let first = store.capture_registered(&report, "hkcu/64/app", 10).unwrap();
        report.apps[0].location = "D".into();
        let second = store.capture_registered(&report, "hkcu/64/app", 20).unwrap();
        assert!(first < second);
        assert_eq!(
            store.snapshot_history("hkcu/64/app").unwrap(),
            vec![(second, 20), (first, 10)]
        );
        assert_eq!(
            store.snapshot("hkcu/64/app", first).unwrap().resources[0].original,
            "C"
        );
        (first, second)
    };
    let store = Store::open_path(&path).unwrap();
    assert_eq!(store.snapshot("hkcu/64/app", first).unwrap().resources[0].original, "C");
    assert_eq!(store.snapshot("hkcu/64/app", second).unwrap().resources[0].original, "D");
    assert_eq!(
        store.resources("hkcu/64/app").unwrap().unwrap()[0].original,
        "D"
    );
}
