//! Managed root resource evidence types.
//!
//! Everything here is an observation or a pure-data association. A bound root,
//! an overlap between roots, and a change summary are evidence only: they never
//! prove ownership, never assert installer causality, and are never authority
//! to delete, move, or otherwise modify anything.

use crate::monitor::{diff_observations, ChangeKind, Observation};

use serde::{Deserialize, Serialize};

use std::path::Path;

/// Maximum number of change examples retained by a summary.
pub const MAX_SUMMARY_EXAMPLES: usize = 20;

/// A managed root associated with a registration.
///
/// This is a mere association recorded as data; it does not establish that the
/// registration owns, created, or may remove the root.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoundRoot {
    pub id: String,
    pub registration_id: String,
    pub app_name: String,
    pub root_display: String,
    pub approved_unix: i64,
    pub shared: bool,
}

/// Counts of observed changes, one per [`ChangeKind`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeCounts {
    pub created: usize,
    pub changed: usize,
    pub missing: usize,
}

/// A recorded summary of one managed root's observations.
///
/// The counts and examples describe recorded differences only. They grant no
/// ownership and never justify deletion.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ObservationSummary {
    pub root: BoundRoot,
    pub scans: u64,
    pub last_unix: Option<i64>,
    #[serde(default)]
    pub actual_root: Option<String>,
    pub files: usize,
    pub bytes: u64,
    pub baseline: ChangeCounts,
    pub previous: ChangeCounts,
    pub examples: Vec<(String, ChangeKind)>,
}

/// Validates and summarizes every change between two observations.
///
/// Delegates validation and deterministic ordering to [`diff_observations`],
/// then counts every returned change and keeps the first
/// [`MAX_SUMMARY_EXAMPLES`] as examples. The result is advisory only.
pub(crate) fn summarize_changes(
    before: &Observation,
    after: &Observation,
) -> Result<(ChangeCounts, Vec<(String, ChangeKind)>), String> {
    let changes = diff_observations(before, after)?;

    let mut counts = ChangeCounts::default();
    let mut examples = Vec::new();

    for change in changes {
        match change.kind {
            ChangeKind::Created => counts.created += 1,
            ChangeKind::MetadataChanged => counts.changed += 1,
            ChangeKind::Missing => counts.missing += 1,
        }
        if examples.len() < MAX_SUMMARY_EXAMPLES {
            examples.push((change.relative.to_string_lossy().into_owned(), change.kind));
        }
    }

    Ok((counts, examples))
}

/// Returns whether two root strings share a component prefix, case-insensitively.
///
/// Both sides are lowercased, treated as Windows-style paths (backslashes and
/// slashes are both separators), and compared component by component. This
/// reads no filesystem state. An overlap is a mere association between two
/// paths and proves nothing about ownership or what may be deleted.
pub(crate) fn roots_overlap(a: &str, b: &str) -> bool {
    if a.trim().is_empty() || b.trim().is_empty() {
        return false;
    }

    let a = a.to_lowercase().replace('\\', "/");
    let b = b.to_lowercase().replace('\\', "/");
    let a: Vec<_> = Path::new(&a).components().collect();
    let b: Vec<_> = Path::new(&b).components().collect();

    let (shorter, longer) = if a.len() <= b.len() { (&a, &b) } else { (&b, &a) };

    shorter.iter().zip(longer.iter()).all(|(left, right)| {
        left.as_os_str().to_string_lossy().to_lowercase()
            == right.as_os_str().to_string_lossy().to_lowercase()
    })
}
