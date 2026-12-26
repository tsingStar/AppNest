use appnest_core::monitor::{diff_observations, scan_directory, ChangeKind};
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// Returns the canonicalized fixture root inside the temporary directory.
///
/// Canonicalizing first keeps the scan's ancestor checks away from any
/// platform-level temp-directory links while still exercising a real
/// directory tree. Only dedicated fixture data is ever created here.
fn fixture_root(temp: &TempDir) -> PathBuf {
    fs::canonicalize(temp.path()).expect("canonicalize fixture root")
}

#[test]
fn scan_directory_observes_created_changed_and_missing_files() {
    let temp = TempDir::new().expect("create temporary fixture directory");
    let root = fixture_root(&temp);

    let nested_dir = root.join("nested");
    fs::create_dir(&nested_dir).expect("create nested fixture directory");
    let nested_file = nested_dir.join("nested.txt");
    fs::write(&nested_file, b"nested original").expect("write nested fixture file");
    let root_file = root.join("root.txt");
    fs::write(&root_file, b"root original").expect("write root fixture file");

    let nested_relative = Path::new("nested").join("nested.txt");

    let before = scan_directory(&root, 64).expect("initial scan of fixture root");
    assert_eq!(before.root, root);
    assert_eq!(before.files.len(), 2);
    assert!(before.files.contains_key(Path::new("root.txt")));
    assert!(before.files.contains_key(&nested_relative));

    // Mutate only dedicated fixture files: create one, change one, remove one.
    let created_file = root.join("created.txt");
    fs::write(&created_file, b"created").expect("create added fixture file");
    fs::write(&root_file, b"root modified content").expect("modify root fixture file");
    fs::remove_file(&nested_file).expect("remove nested fixture file");

    let after = scan_directory(&root, 64).expect("second scan of fixture root");
    assert_eq!(after.root, root);
    assert_eq!(after.files.len(), 2);
    assert!(after.files.contains_key(Path::new("created.txt")));
    assert!(!after.files.contains_key(&nested_relative));

    let changes = diff_observations(&before, &after).expect("diff fixture observations");
    assert_eq!(changes.len(), 3);

    let created = &changes[0];
    assert_eq!(created.relative, Path::new("created.txt"));
    assert_eq!(created.kind, ChangeKind::Created);
    assert!(created.before.is_none());
    assert_eq!(created.after.as_ref().map(|stamp| stamp.bytes), Some(7));

    let missing = &changes[1];
    assert_eq!(missing.relative, nested_relative);
    assert_eq!(missing.kind, ChangeKind::Missing);
    assert!(missing.before.is_some());
    assert!(missing.after.is_none());

    let changed = &changes[2];
    assert_eq!(changed.relative, Path::new("root.txt"));
    assert_eq!(changed.kind, ChangeKind::MetadataChanged);
    let before_stamp = changed.before.as_ref().expect("changed entry has before");
    let after_stamp = changed.after.as_ref().expect("changed entry has after");
    assert_eq!(before_stamp.bytes, 13);
    assert_eq!(after_stamp.bytes, 21);
    assert_ne!(before_stamp, after_stamp);

    // The fixture now holds three entries (two files and one directory), so a
    // cap of two cannot succeed and must not return a partial observation.
    let error = scan_directory(&root, 2).expect_err("cap of two must fail");
    assert!(
        error.contains("entry cap"),
        "unexpected cap error: {}",
        error
    );
}

#[test]
fn scan_directory_rejects_invalid_roots_and_caps() {
    let temp = TempDir::new().expect("create temporary fixture directory");
    let root = fixture_root(&temp);

    let regular_file = root.join("fixture.txt");
    fs::write(&regular_file, b"fixture").expect("write fixture file");

    let error = scan_directory(&root, 0).expect_err("zero cap must fail");
    assert!(error.contains("cap"), "unexpected zero-cap error: {}", error);

    let relative_root = Path::new("relative").join("fixture");
    let error = scan_directory(&relative_root, 8).expect_err("relative root must fail");
    assert!(
        error.contains("absolute"),
        "unexpected relative-root error: {}",
        error
    );

    let error = scan_directory(&regular_file, 8).expect_err("regular file root must fail");
    assert!(
        error.contains("directory"),
        "unexpected file-root error: {}",
        error
    );
}
