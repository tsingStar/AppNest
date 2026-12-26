//! Missing-only original-location restore. Never overwrites or deletes existing
//! target files. Verified same-volume staging precedes each no-replace move.
//! Not an atomic tree transaction: a failure can leave some new files and the
//! audit directory; no automatic deletion or rollback of user data.
use crate::{
    backup_capacity::ensure_capacity,
    backup_capture::{checked_dir,create_new_dir,make_parents,relative_name,write_verified_new},
    backup_io::{checked_file_path,copy_verified,disjoint_roots,hash_reader,open_read},
    backup_manifest::{validate_backup_limits,validate_backup_relative,validate_capture_id,BackupManifest},
    backup_verify::{verify_backup,verify_file_set},
    monitor::{scan_directory,validate_scan_root},
    restore_move::move_staged_no_replace,
    restore_plan::{RestoreChange,RestoreDisposition},
    restore_preview::preview_original_location,
};
use std::{collections::BTreeMap,fs,io::ErrorKind,path::{Path,PathBuf}};

pub const MAX_MISSING_APPLY:usize=100;

/// Existing ancestors must be ordinary directories; missing parents are only
/// candidates for later creation. An existing empty directory at the filename
/// is also a conflict, even though file-only previews do not represent it.
fn preflight_missing(root:&Path,relative:&str)->Result<(),String>{
    validate_backup_relative(relative)?;
    checked_dir(root)?;
    let mut path=root.to_owned();
    let mut parts=relative.split('/').peekable();
    while let Some(part)=parts.next(){
        path.push(part);
        match fs::symlink_metadata(&path){
            Ok(_) if parts.peek().is_none()=>return Err("restore destination already exists".into()),
            Ok(_)=>{checked_dir(&path)?;},
            Err(e) if e.kind()==ErrorKind::NotFound=>return Ok(()),
            Err(e)=>return Err(e.to_string()),
        }
    }
    Err("restore destination already exists".into())
}

/// Apply a freshly reverified plan supplied by a trusted confirmed caller.
/// Returns the number of verified restored files and local audit directory.
pub fn restore_missing(vault:&Path,id:&str,target:&Path,operation_id:&str,at:i64,
    expected:&[RestoreChange],max_entries:usize,max_bytes:u64)->Result<(usize,PathBuf),String>{
    validate_capture_id(operation_id)?;
    validate_capture_id(id)?;
    validate_backup_limits(max_entries,max_bytes)?;
    let vault=validate_scan_root(vault)?;
    let target=validate_scan_root(target)?;
    disjoint_roots(&vault,&target)?;
    let fresh=preview_original_location(&vault,id,&target,operation_id,at,max_entries,max_bytes)?;
    if fresh!=expected{return Err("restore preview changed; create a new preview".into());}
    let entries=fresh.iter().filter(|r|r.disposition==RestoreDisposition::MissingCandidate)
        .map(|r|r.backup.clone().ok_or("missing backup entry")).collect::<Result<Vec<_>,_>>()?;
    if entries.is_empty()||entries.len()>MAX_MISSING_APPLY{return Err("restore only supports 1 to 100 missing candidates".into());}
    let backup=verify_backup(&vault,id,max_entries,max_bytes)?;
    let subset=BackupManifest::new(operation_id.into(),at,target.to_str().ok_or("non-Unicode target")?.into(),entries,max_entries,max_bytes)?;
    ensure_capacity(&target,&subset)?;
    let stage_name=format!("appnest-restore-{operation_id}");
    validate_backup_relative(&stage_name)?;
    let stage_key=stage_name.to_lowercase();
    for entry in &backup.entries{
        let key=entry.relative.to_lowercase();
        if key==stage_key || key.starts_with(&(stage_key.clone()+"/")){
            return Err("restore audit directory conflicts with a backup path".into());
        }
    }
    for entry in &subset.entries{
        if !backup.entries.contains(entry){return Err("backup changed since preview".into());}
        preflight_missing(&target,&entry.relative)?;
    }
    let source=checked_dir(&vault.join(id).join("files"))?;
    let observation=scan_directory(&source,max_entries)?;
    let mut stamps=BTreeMap::new();
    for (relative,stamp) in &observation.files{stamps.insert(relative_name(relative)?,stamp);}
    let audit=create_new_dir(&target.join(&stage_name))?;
    let mut moved=0usize;
    let result=(||->Result<(),String>{
        let files=create_new_dir(&audit.join("files"))?;
        let plan=serde_json::to_vec(&subset).map_err(|e|e.to_string())?;
        write_verified_new(&audit.join("plan.json"),&plan)?;
        for entry in &subset.entries{
            let stamp=stamps.get(&entry.relative).ok_or("missing verified source")?;
            if stamp.bytes!=entry.bytes{return Err("backup file size changed".into());}
            make_parents(&files,&entry.relative)?;
            let staged=copy_verified(&source,&files,&entry.relative,entry.bytes,stamp.modified)?;
            if &staged!=entry{return Err("staged file does not match backup".into());}
        }
        verify_file_set(&files,&subset,max_entries)?;
        if verify_backup(&vault,id,max_entries,max_bytes)?!=backup{return Err("backup changed during staging".into());}
        // Refuse any newly appeared candidate before committing the first file.
        for entry in &subset.entries{preflight_missing(&target,&entry.relative)?;}
        for (index,entry) in subset.entries.iter().enumerate(){
            preflight_missing(&target,&entry.relative)?;
            make_parents(&target,&entry.relative)?;
            let staged=checked_file_path(&files,&entry.relative)?;
            let destination=checked_file_path(&target,&entry.relative)?;
            let journal=serde_json::to_vec(entry).map_err(|e|e.to_string())?;
            write_verified_new(&audit.join(format!("pending-{index}.json")),&journal)?;
            move_staged_no_replace(&staged,&destination)?;
            moved+=1;
            let mut file=open_read(&destination)?;
            let (n,hash)=hash_reader(&mut file,entry.bytes)?;
            if n!=entry.bytes||hash!=entry.sha256{return Err("post-move integrity verification failed".into());}
            write_verified_new(&audit.join(format!("applied-{index}.json")),&journal)?;
        }
        let receipt=serde_json::to_vec(&serde_json::json!({
            "capture_id":id,"operation_id":operation_id,"restored_count":moved,
            "scope":"missing_only_existing_files_protected"
        })).map_err(|e|e.to_string())?;
        write_verified_new(&audit.join("receipt.json"),&receipt)?;
        Ok(())
    })();
    result.map_err(|e|format!("missing restore incomplete: {e}; {moved} files moved; audit {}",audit.display()))?;
    Ok((moved,audit))
}
