//! Verified recovery into a new explicitly selected directory, never in-place.
//! Failure leaves an incomplete new directory without a success receipt.
use crate::backup_capture::{checked_dir,create_new_dir,make_parents,write_verified_new,relative_name};
use crate::backup_io::{copy_verified,disjoint_roots};
use crate::backup_manifest::{validate_capture_id,validate_backup_limits};
use crate::backup_verify::{verify_backup,verify_file_set};
use crate::monitor::{scan_directory,validate_scan_root};
use std::{collections::BTreeMap,path::{Path,PathBuf}};

/// Explicit vault and destination are revalidated. Never uses recorded display
/// paths as authority. Content only: no ACL, streams, executable launch or
/// original-location changes; caller must explain the scope before confirmation.
pub fn restore_to_new(vault:&Path,id:&str,destination:&Path,restore_id:&str,
    max_entries:usize,max_bytes:u64)->Result<PathBuf,String>{
    validate_capture_id(id)?;
    validate_capture_id(restore_id)?;
    validate_backup_limits(max_entries,max_bytes)?;
    let vault=validate_scan_root(vault)?;
    let destination=validate_scan_root(destination)?;
    disjoint_roots(&vault,&destination)?;
    let manifest=verify_backup(&vault,id,max_entries,max_bytes)?;
    let total=manifest.validate(max_entries,max_bytes)?;
    crate::backup_capacity::ensure_capacity(&destination,&manifest)?;
    let source=checked_dir(&vault.join(id).join("files"))?;
    let observation=scan_directory(&source,max_entries)?;
    let mut stamps=BTreeMap::new();
    for (path,stamp) in &observation.files{stamps.insert(relative_name(path)?,stamp);}
    if stamps.len()!=manifest.entries.len(){return Err("backup changed before restore".into());}
    // Preflight the source mapping and sizes before creating any destination.
    for entry in &manifest.entries{
        let stamp=stamps.get(&entry.relative).ok_or("backup file missing before restore")?;
        if stamp.bytes!=entry.bytes||stamp.modified.is_none(){return Err("backup file metadata changed".into());}
    }
    checked_dir(&destination)?;
    let target=create_new_dir(&destination.join(restore_id))?;
    let files=create_new_dir(&target.join("files"))?;
    for entry in &manifest.entries{
        let stamp=stamps.get(&entry.relative).ok_or("backup file missing")?;
        make_parents(&files,&entry.relative)?;
        let copied=copy_verified(&source,&files,&entry.relative,stamp.bytes,stamp.modified)?;
        if &copied!=entry{return Err("restored content differs from verified manifest".into());}
    }
    if verify_backup(&vault,id,max_entries,max_bytes)?!=manifest{return Err("backup changed during restore".into());}
    verify_file_set(&files,&manifest,max_entries)?;
    let receipt=serde_json::to_vec(&serde_json::json!({
        "capture_id":id,"restore_id":restore_id,"file_count":manifest.entries.len(),
        "bytes":total,"scope":"new_directory_only"
    })).map_err(|e|e.to_string())?;
    checked_dir(&target)?;
    write_verified_new(&target.join("restore_receipt.json"),&receipt)?;
    Ok(files)
}
