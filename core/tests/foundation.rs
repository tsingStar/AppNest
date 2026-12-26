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
