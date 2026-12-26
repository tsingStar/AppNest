//! Bounded, read-only metadata observation and pure-data diffing for the
//! AppNest monitor.
//!
//! This module performs only a bounded, read-only observation of file metadata,
//! and otherwise compares the already-collected observations purely as data. It
//! never reads file contents and never writes, deletes, or executes anything.
//!
//! The diff is advisory: a reported change means the recorded byte count or
//! observed modification time differed between two observations. It does not
//! assert content equality, content hashing, or exclusive ownership, and a
//! `Missing`/`Created` entry is an observation only, never authority to clean
//! up or delete anything.

use super::Resource;

use serde::{Deserialize, Serialize};

use std::collections::BTreeMap;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::SystemTime;

/// Windows file attribute bit marking a reparse point (includes junctions and
/// symbolic links). On other platforms this is never set.
#[cfg(windows)]
const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;

/// Returns whether the metadata describes a Windows reparse point.
fn is_reparse_point(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0
    }
    #[cfg(not(windows))]
    {
        let _ = meta;
        false
    }
}

pub trait Observer {
    fn changes(&mut self) -> Result<Vec<Resource>, String>;
}

/// Recorded metadata for a single file at observation time.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileStamp {
    pub bytes: u64,
    pub modified: Option<SystemTime>,
}

/// A recorded set of files under a single root.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Observation {
    pub root: PathBuf,
    pub files: BTreeMap<PathBuf, FileStamp>,
}

/// The kind of difference observed for a relative path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChangeKind {
    Created,
    MetadataChanged,
    Missing,
}

/// A single observed difference between two observations.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FileChange {
    pub relative: PathBuf,
    pub kind: ChangeKind,
    pub before: Option<FileStamp>,
    pub after: Option<FileStamp>,
}

/// Validates that a map key is a nonempty, purely relative path made only of
/// normal components.
fn validate_relative(key: &Path) -> Result<(), String> {
    let mut has_normal = false;
    for component in key.components() {
        match component {
            Component::Normal(_) => has_normal = true,
            _ => {
                return Err(format!(
                    "observation key must be a purely relative path without root, prefix, current, or parent components: {:?}",
                    key
                ));
            }
        }
    }
    if !has_normal {
        return Err("observation key must not be empty".to_string());
    }
    Ok(())
}

/// Compares two observations of the exact same root.
///
/// Returns changes sorted deterministically by relative path. Both inputs are
/// validated before any comparison so invalid keys never produce a partial
/// result.
pub fn diff_observations(
    before: &Observation,
    after: &Observation,
) -> Result<Vec<FileChange>, String> {
    if before.root != after.root {
        return Err(format!(
            "cannot diff observations with different roots: {:?} vs {:?}",
            before.root, after.root
        ));
    }

    for key in before.files.keys() {
        validate_relative(key)?;
    }
    for key in after.files.keys() {
        validate_relative(key)?;
    }

    let mut changes = Vec::new();

    for (relative, before_stamp) in &before.files {
        match after.files.get(relative) {
            Some(after_stamp) => {
                if before_stamp != after_stamp {
                    changes.push(FileChange {
                        relative: relative.clone(),
                        kind: ChangeKind::MetadataChanged,
                        before: Some(before_stamp.clone()),
                        after: Some(after_stamp.clone()),
                    });
                }
            }
            None => changes.push(FileChange {
                relative: relative.clone(),
                kind: ChangeKind::Missing,
                before: Some(before_stamp.clone()),
                after: None,
            }),
        }
    }

    for (relative, after_stamp) in &after.files {
        if !before.files.contains_key(relative) {
            changes.push(FileChange {
                relative: relative.clone(),
                kind: ChangeKind::Created,
                before: None,
                after: Some(after_stamp.clone()),
            });
        }
    }

    changes.sort_by(|a, b| a.relative.cmp(&b.relative));
    Ok(changes)
}

/// Performs a bounded, read-only, metadata-only observation of `root`.
///
/// `root` must be an absolute directory that is not itself a drive/filesystem
/// root, and must not contain parent-directory (`..`) components. On Windows,
/// the first component must be a drive prefix (`Prefix::Disk` or
/// `Prefix::VerbatimDisk`), so UNC, network, and device prefixes are rejected
/// without being accessed. That check restricts path syntax only: it does not
/// prove the drive is physically local, because a mapped drive letter can still
/// refer to a remote share. Actual drive type and mapped-drive verification is
/// required before any future UI or installer integration; it is not performed
/// here. The root and
/// every ancestor are inspected with `symlink_metadata`; symlinks, Windows
/// reparse points (including junctions), and non-directory ancestors are
/// rejected. Only after those checks does the root get canonicalized. Entries
/// are then enumerated iteratively with `read_dir`, using `symlink_metadata`
/// for each one; symlinks, reparse points, and non-regular files are rejected.
/// Links are never followed intentionally.
///
/// At most `max_entries` entries (files and directories alike) are accepted;
/// exceeding the cap or hitting any IO/metadata error fails the whole scan, so
/// a successful return is a complete observation and an error never yields a
/// partial observation.
///
/// No file contents are read and nothing is written or executed. The result
/// records only relative path, byte length, and modification time, so changes
/// made after the corresponding metadata call are not observed, and an absent
/// modification time is an error. This routine is not a security boundary: the
/// Windows prefix check above is a syntax restriction rather than proof of a
/// local drive, callers that need a genuinely local drive must verify drive type
/// and mapped drives themselves, and the scan offers no protection against
/// concurrent filesystem races (for example,
/// paths being swapped for links between the metadata check and a later use),
/// and the returned metadata is advisory only.
pub fn scan_directory(root: &Path, max_entries: usize) -> Result<Observation, String> {
    if !root.is_absolute() {
        return Err(format!("scan root must be an absolute path: {:?}", root));
    }
    // Reject UNC, network, and device prefixes on Windows before any metadata
    // call. This restricts path syntax to drive letters only; it does not prove
    // the drive is local, since a mapped drive letter can be remote.
    #[cfg(windows)]
    {
        match root.components().next() {
            Some(Component::Prefix(prefix))
                if matches!(
                    prefix.kind(),
                    std::path::Prefix::Disk(_) | std::path::Prefix::VerbatimDisk(_)
                ) => {}
            _ => {
                return Err(format!(
                    "scan root must be a local drive path on Windows (no UNC, network, or device prefixes): {:?}",
                    root
                ));
            }
        }
    }
    if root.parent().is_none() {
        return Err(format!(
            "scan root must not be a drive or filesystem root: {:?}",
            root
        ));
    }
    if root
        .components()
        .any(|component| matches!(component, Component::ParentDir))
    {
        return Err(format!(
            "scan root must not contain parent-directory components: {:?}",
            root
        ));
    }
    if max_entries == 0 {
        return Err("scan entry cap must be positive".to_string());
    }

    // Validate the root and every ancestor without following links.
    for ancestor in root.ancestors() {
        let meta = fs::symlink_metadata(ancestor).map_err(|error| {
            format!(
                "failed to read metadata for ancestor {:?}: {}",
                ancestor, error
            )
        })?;
        if meta.file_type().is_symlink() || is_reparse_point(&meta) {
            return Err(format!(
                "scan root ancestor must not be a symlink or reparse point: {:?}",
                ancestor
            ));
        }
        if !meta.is_dir() {
            return Err(format!(
                "scan root ancestor must be a directory: {:?}",
                ancestor
            ));
        }
    }

    // Canonicalize only after confirming the chain has no links or reparse
    // points.
    let canonical_root = fs::canonicalize(root)
        .map_err(|error| format!("failed to canonicalize scan root {:?}: {}", root, error))?;

    let mut files = BTreeMap::new();
    let mut pending = vec![canonical_root.clone()];
    let mut entries_seen: usize = 0;

    while let Some(directory) = pending.pop() {
        let reader = fs::read_dir(&directory)
            .map_err(|error| format!("failed to read directory {:?}: {}", directory, error))?;

        for entry in reader {
            let entry = entry.map_err(|error| {
                format!("failed to read entry in directory {:?}: {}", directory, error)
            })?;
            entries_seen += 1;
            if entries_seen > max_entries {
                return Err(format!(
                    "scan exceeded the entry cap of {} at {:?}",
                    max_entries,
                    entry.path()
                ));
            }

            let path = entry.path();
            let meta = fs::symlink_metadata(&path)
                .map_err(|error| format!("failed to read metadata for {:?}: {}", path, error))?;
            let file_type = meta.file_type();

            if file_type.is_symlink() || is_reparse_point(&meta) {
                return Err(format!(
                    "scan encountered a symlink or reparse point: {:?}",
                    path
                ));
            }

            if file_type.is_dir() {
                pending.push(path);
            } else if file_type.is_file() {
                let relative = path.strip_prefix(&canonical_root).map_err(|error| {
                    format!("failed to make {:?} relative to root: {}", path, error)
                })?;
                validate_relative(relative).map_err(|error| {
                    format!("invalid observed relative path {:?}: {}", relative, error)
                })?;
                let modified = meta.modified().map_err(|error| {
                    format!("failed to read modification time for {:?}: {}", path, error)
                })?;
                files.insert(
                    relative.to_path_buf(),
                    FileStamp {
                        bytes: meta.len(),
                        modified: Some(modified),
                    },
                );
            } else {
                return Err(format!(
                    "scan encountered a non-regular file: {:?}",
                    path
                ));
            }
        }
    }

    Ok(Observation {
        root: canonical_root,
        files,
    })
}
