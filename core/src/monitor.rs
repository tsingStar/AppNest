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

/// `GetDriveTypeW` result for fixed media (a local hard disk or SSD).
#[cfg(windows)]
const DRIVE_FIXED: u32 = 3;

// Minimal, explicit binding to the documented Win32 API. No new dependency is
// introduced; kernel32 is a system library.
#[cfg(windows)]
#[link(name = "kernel32")]
extern "system" {
    /// Returns the type of the drive containing `root_path_name`, which must be
    /// a root path such as `C:\` (letter, colon, trailing backslash).
    /// <https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-getdrivetypew>
    fn GetDriveTypeW(root_path_name: *const u16) -> u32;
}

/// Extracts the ASCII drive letter from a `Disk` or `VerbatimDisk` prefix.
///
/// Rejects UNC, network, and device prefixes using path syntax only, without
/// accessing the path.
#[cfg(windows)]
fn disk_prefix_letter(path: &Path) -> Result<u8, String> {
    match path.components().next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            std::path::Prefix::Disk(letter) | std::path::Prefix::VerbatimDisk(letter) => {
                Ok(letter)
            }
            _ => Err(format!(
                "scan root must be a local drive path on Windows (no UNC, network, or device prefixes): {:?}",
                path
            )),
        },
        _ => Err(format!(
            "scan root must be a local drive path on Windows (no UNC, network, or device prefixes): {:?}",
            path
        )),
    }
}

/// Rejects any Windows root whose drive is not fixed media.
///
/// The letter comes from path syntax only. Its type is queried with
/// `GetDriveTypeW` and only `DRIVE_FIXED` (3) is accepted; every other or
/// unknown type is rejected before any metadata call, so the path is never
/// accessed for those. This is a coarse media gate, not an identity check.
#[cfg(windows)]
fn ensure_fixed_drive(path: &Path) -> Result<(), String> {
    let letter = disk_prefix_letter(path)?;

    // `GetDriveTypeW` requires a root path of the form `X:\`, so the buffer is
    // exactly: drive letter, colon, backslash, nul terminator.
    let mut root_path: [u16; 4] = [0; 4];
    root_path[0] = u16::from(letter);
    root_path[1] = u16::from(b':');
    root_path[2] = u16::from(b'\\');
    root_path[3] = 0;

    // SAFETY: `root_path` is a stack-allocated, fully initialized,
    // nul-terminated UTF-16 buffer ("X:\") of exactly 4 `u16` values that
    // outlives this call. `as_ptr` is valid for reads until and including the
    // terminator, and `GetDriveTypeW` neither retains the pointer nor writes
    // through it.
    let drive_type = unsafe { GetDriveTypeW(root_path.as_ptr()) };

    if drive_type != DRIVE_FIXED {
        return Err(format!(
            "scan root must reside on fixed local media (GetDriveTypeW returned {}, not DRIVE_FIXED): {:?}",
            drive_type, path
        ));
    }
    Ok(())
}

/// Validates a scan root and returns its canonical form.
///
/// This performs no traversal and reads no directory contents. In order it
/// checks that the path is absolute; that on Windows it has a drive-letter
/// prefix (`Prefix::Disk` or `Prefix::VerbatimDisk`) whose `GetDriveTypeW`
/// type is `DRIVE_FIXED`, which happens before any metadata call; that the path
/// is not a drive/filesystem root; and that it contains no parent-directory
/// (`..`) components. The root and every ancestor are then inspected with
/// `symlink_metadata`, rejecting symlinks, Windows reparse points (including
/// junctions), and non-directories. Only after those checks is the root
/// canonicalized. On Windows the canonical root is checked again for a fixed
/// drive prefix/type and rejected if it is itself a drive/filesystem root.
/// Non-Windows platforms keep the absolute, non-root, no-parent, and
/// ancestor-metadata checks without any drive gate.
///
/// The fixed-media gate only distinguishes fixed drives from other drive
/// types. It does not establish media identity, does not detect a substitution
/// between this check and a later use (TOCTOU), and is not a security boundary.
pub(crate) fn validate_scan_root(root: &Path) -> Result<PathBuf, String> {
    if !root.is_absolute() {
        return Err(format!("scan root must be an absolute path: {:?}", root));
    }
    // Fixed drive gate first: on Windows, no metadata is read for a path whose
    // drive is not fixed media, and no metadata read happens before this.
    #[cfg(windows)]
    ensure_fixed_drive(root)?;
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

    // Re-check the canonical path: canonicalization can change the prefix form,
    // and a canonical drive/filesystem root must never be traversed.
    #[cfg(windows)]
    {
        ensure_fixed_drive(&canonical_root)?;
        if canonical_root.parent().is_none() {
            return Err(format!(
                "canonical scan root must not be a drive or filesystem root: {:?}",
                canonical_root
            ));
        }
    }

    Ok(canonical_root)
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
/// `root` is validated by [`validate_scan_root`], which enforces an absolute
/// path, no parent-directory (`..`) components, a non-root path, and a chain of
/// ancestors that are real directories rather than symlinks or Windows reparse
/// points. On Windows it additionally requires a drive-letter prefix
/// (`Prefix::Disk` or `Prefix::VerbatimDisk`) whose `GetDriveTypeW` type is
/// `DRIVE_FIXED`; UNC, network, and device prefixes, and non-fixed or unknown
/// drive types, are rejected without accessing the contents. That fixed-media
/// gate is a coarse check only: it is not media identity, not a TOCTOU or
/// security boundary, and says nothing about whether any installer or cleaner
/// should act on the result. The canonical root returned by the helper is
/// re-checked on Windows so a canonical drive/filesystem root is never
/// traversed. Entries are then enumerated iteratively with `read_dir`, using
/// `symlink_metadata` for each one; symlinks, reparse points, and non-regular
/// files are rejected. Links are never followed intentionally.
///
/// At most `max_entries` entries (files and directories alike) are accepted;
/// the cap must be positive, and exceeding the cap or hitting any IO/metadata
/// error fails the whole scan, so a successful return is a complete observation
/// and an error never yields a partial observation.
///
/// No file contents are read and nothing is written or executed. The result
/// records only relative path, byte length, and modification time, so changes
/// made after the corresponding metadata call are not observed, and an absent
/// modification time is an error. The observation offers no protection against
/// concurrent filesystem races (for example, paths being swapped for links
/// between the metadata check and a later use), and the returned metadata is
/// advisory only.
pub fn scan_directory(root: &Path, max_entries: usize) -> Result<Observation, String> {
    if max_entries == 0 {
        return Err("scan entry cap must be positive".to_string());
    }

    let canonical_root = validate_scan_root(root)?;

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
