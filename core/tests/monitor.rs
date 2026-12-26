//! Pure-data tests for `monitor::diff_observations`.
//!
//! These tests use only synthetic `FileStamp` values; they do not touch the
//! filesystem, shells, or any OS metadata.

use appnest_core::monitor::{diff_observations, ChangeKind, FileChange, FileStamp, Observation};

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::time::{Duration, UNIX_EPOCH};

fn path(relative: &str) -> PathBuf {
    PathBuf::from(relative)
}

fn stamp(bytes: u64, secs: u64) -> FileStamp {
    FileStamp {
        bytes,
        modified: Some(UNIX_EPOCH + Duration::from_secs(secs)),
    }
}

fn observation(root: &str, files: &[(&str, FileStamp)]) -> Observation {
    let mut map = BTreeMap::new();
    for (relative, value) in files {
        map.insert(path(relative), value.clone());
    }
    Observation {
        root: path(root),
        files: map,
    }
}

fn change(
    relative: &str,
    kind: ChangeKind,
    before: Option<FileStamp>,
    after: Option<FileStamp>,
) -> FileChange {
    FileChange {
        relative: path(relative),
        kind,
        before,
        after,
    }
}

#[test]
fn reports_created_changed_missing_and_unchanged_in_sorted_order() {
    let unchanged = FileStamp {
        bytes: 7,
        modified: None,
    };
    let before = observation(
        "/synthetic/root",
        &[
            ("b.txt", stamp(10, 100)),
            ("d/a.txt", unchanged.clone()),
            ("gone.txt", stamp(3, 30)),
        ],
    );
    let after = observation(
        "/synthetic/root",
        &[
            ("b.txt", stamp(11, 100)),
            ("d/a.txt", unchanged.clone()),
            ("new/z.txt", stamp(5, 50)),
        ],
    );

    let changes = diff_observations(&before, &after).expect("same root should diff");

    assert_eq!(
        changes,
        vec![
            change(
                "b.txt",
                ChangeKind::MetadataChanged,
                Some(stamp(10, 100)),
                Some(stamp(11, 100)),
            ),
            change(
                "gone.txt",
                ChangeKind::Missing,
                Some(stamp(3, 30)),
                None,
            ),
            change(
                "new/z.txt",
                ChangeKind::Created,
                None,
                Some(stamp(5, 50)),
            ),
        ],
        "unchanged d/a.txt must be omitted and paths sorted"
    );
}

#[test]
fn timestamp_change_at_same_length_is_metadata_changed() {
    let before = observation("/synthetic/root", &[("same.bin", stamp(42, 1_000))]);
    let after = observation("/synthetic/root", &[("same.bin", stamp(42, 2_000))]);

    let changes = diff_observations(&before, &after).expect("same root should diff");

    assert_eq!(
        changes,
        vec![change(
            "same.bin",
            ChangeKind::MetadataChanged,
            Some(stamp(42, 1_000)),
            Some(stamp(42, 2_000)),
        )],
        "equal byte counts with different stamps must still be reported"
    );
    assert_eq!(changes[0].before.as_ref().map(|s| s.bytes), Some(42));
    assert_eq!(changes[0].after.as_ref().map(|s| s.bytes), Some(42));
    assert_ne!(
        changes[0].before.as_ref().and_then(|s| s.modified),
        changes[0].after.as_ref().and_then(|s| s.modified),
    );
}

#[test]
fn parent_escape_and_different_roots_are_rejected() {
    let escaped = observation("/synthetic/root", &[("../escape.txt", stamp(1, 1))]);
    let empty = observation("/synthetic/root", &[]);
    let escape_error = diff_observations(&empty, &escaped)
        .expect_err("parent-directory key must be rejected");
    assert!(
        escape_error.contains("relative"),
        "unexpected escape error: {escape_error}"
    );

    let before = observation("/synthetic/root", &[("a.txt", stamp(1, 1))]);
    let after = observation("/synthetic/other", &[("a.txt", stamp(1, 1))]);
    let root_error =
        diff_observations(&before, &after).expect_err("different roots must be rejected");
    assert!(
        root_error.contains("different roots"),
        "unexpected root error: {root_error}"
    );
}
