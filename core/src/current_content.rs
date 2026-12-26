//! Read-only, bounded observation of current file content as hashed metadata.
//!
//! This produces a [`BackupManifest`] whose entries describe the files currently
//! under an explicitly supplied root, but it is **not** a content backup: nothing
//! is copied, created, written, or deleted, and no directory or tree snapshot is
//! taken. A successful result is evidence about the bytes read during this call
//! only. It grants no ownership, no restore/delete authority, and no permission
//! to act on any path; `root_display` is informational and is never authority.
//! Concurrent filesystem races remain out of scope.
use crate::backup_capture::relative_name;
use crate::backup_io::{checked_file_path,hash_reader,open_read,verify_handle_path};
use crate::backup_manifest::{BackupEntry,BackupManifest,validate_backup_limits,validate_capture_id};
use crate::monitor::{scan_directory,validate_scan_root};
use std::fs;
use std::path::Path;

/// Observes the regular files under `root` and returns their relative names,
/// byte lengths, and SHA-256 digests as a manifest.
///
/// `id`, `max_entries`, and `max_bytes` are validated before any filesystem
/// access. The root is then canonicalized by [`validate_scan_root`] and scanned
/// with [`scan_directory`], which rejects symlinks, reparse points, and
/// non-regular files and never follows links. Every observed name is converted
/// with [`relative_name`], and names, sizes, case collisions, and file/directory
/// conflicts are preflighted through [`BackupManifest::new`] using dummy digests
/// before any file content is read.
///
/// Each file is then re-opened through [`checked_file_path`]/[`open_read`] (which
/// verifies the opened handle path), hashed with [`hash_reader`] under the exact
/// expected byte cap, and its size and modification time are checked against the
/// original observation both before and after reading. Finally the directory is
/// rescanned and must match the initial metadata snapshot exactly; otherwise the
/// observation is rejected as incomplete or changed. An error never yields a
/// partial manifest.
pub fn observe_current_content(root:&Path,id:&str,at:i64,max_entries:usize,max_bytes:u64)
    ->Result<BackupManifest,String>{
    // Validate caller-controlled inputs before touching the filesystem.
    validate_capture_id(id)?;
    validate_backup_limits(max_entries,max_bytes)?;
    let root=validate_scan_root(root)?;
    let before=scan_directory(&root,max_entries)?;
    if before.root!=root{return Err("current content root changed before observation".into());}
    // Informational only; never used to authorize any path.
    let display=root.to_str().ok_or("non-Unicode source root")?.to_owned();

    let mut planned=Vec::new();
    for (relative,stamp) in &before.files{
        if stamp.modified.is_none(){return Err("missing source modified time".into());}
        planned.push((relative_name(relative)?,stamp.clone()));
    }

    // Preflight every name, byte total, case collision, and file/directory
    // conflict before reading any content. Digests are placeholders here.
    BackupManifest::new(id.into(),at,display.clone(),
        planned.iter().map(|(name,stamp)|BackupEntry{
            relative:name.clone(),bytes:stamp.bytes,sha256:"0".repeat(64),
        }).collect(),
        max_entries,max_bytes)?;

    let mut entries=Vec::new();
    for (name,stamp) in planned{
        let modified=stamp.modified.ok_or("missing source modification time")?;
        let path=checked_file_path(&root,&name)?;
        let mut file=open_read(&path)?;

        // Expected metadata from the initial observation, before reading.
        let opened=file.metadata().map_err(|e|e.to_string())?;
        if opened.len()!=stamp.bytes||opened.modified().ok()!=Some(modified){
            return Err("source metadata changed before observation".into());
        }

        let (bytes,sha)=hash_reader(&mut file,stamp.bytes)?;
        if bytes!=stamp.bytes{return Err("source size changed during observation".into());}

        // Metadata after reading must still match exactly.
        let closed=file.metadata().map_err(|e|e.to_string())?;
        let on_disk=fs::symlink_metadata(&path).map_err(|e|e.to_string())?;
        if closed.len()!=stamp.bytes||closed.modified().ok()!=Some(modified)||
            on_disk.len()!=stamp.bytes||on_disk.modified().ok()!=Some(modified){
            return Err("source changed during observation".into());
        }
        verify_handle_path(&file,&path)?;
        entries.push(BackupEntry{relative:name,bytes,sha256:sha});
    }

    // Reject any add/remove/metadata change, so success is a complete snapshot
    // of the metadata observed for this exact scan.
    if before!=scan_directory(&root,max_entries)?{
        return Err("current content observation incomplete or changed".into());
    }
    BackupManifest::new(id.into(),at,display,entries,max_entries,max_bytes)
}
