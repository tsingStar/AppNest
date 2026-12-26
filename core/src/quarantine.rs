//! Explicit selected-file quarantine, same volume only. No permanent deletion,
//! no overwrite and no ownership inference. A failure retains staged/moved files
//! and journal; only a completed payload has the standard backup marker.
use crate::{
    backup_capacity::ensure_capacity,
    backup_capture::{checked_dir,create_new_dir,make_parents,write_verified_new,MAX_MANIFEST_BYTES},
    backup_io::{checked_file_path,disjoint_roots,hex},
    backup_manifest::{validate_backup_limits,validate_capture_id,BackupManifest},
    backup_verify::verify_file_set,
    conflict_prepare::verify_single_entry,
    monitor::validate_scan_root,
    restore_move::move_staged_no_replace,
    selected_content::{protect_internal_path,MAX_SELECTED_FILES},
};
use sha2::{Digest,Sha256};
use std::{collections::BTreeSet,path::{Path,PathBuf}};

#[cfg(windows)]
fn same_drive(a:&Path,b:&Path)->Result<(),String>{
    use std::path::{Component,Prefix};
    let drive=|p:&Path|match p.components().next(){
        Some(Component::Prefix(p))=>match p.kind(){Prefix::Disk(d)|Prefix::VerbatimDisk(d)=>Some(d),_=>None},
        _=>None,
    };
    match (drive(a),drive(b)){
        (Some(x),Some(y)) if x.eq_ignore_ascii_case(&y)=>Ok(()),
        _=>Err("quarantine requires the same local drive; no cross-volume move".into()),
    }
}
#[cfg(not(windows))]
fn same_drive(_a:&Path,_b:&Path)->Result<(),String>{Err("quarantine supported only on Windows".into())}

// Preflight the two explicitly selected roots without writing or hashing files.
pub fn validate_quarantine_roots(source:&Path,vault:&Path)->Result<(PathBuf,PathBuf),String>{
    let source=validate_scan_root(source)?;
    let vault=validate_scan_root(vault)?;
    disjoint_roots(&source,&vault)?;same_drive(&source,&vault)?;
    Ok((source,vault))
}
/// Trusted caller must obtain confirmation of the exact selected files. Only
/// their fresh fingerprints are moved; unknown/unselected resources are untouched.
pub fn quarantine_selected(source:&Path,vault:&Path,operation_id:&str,at:i64,
    selected:&BackupManifest,max_entries:usize,max_bytes:u64)->Result<(usize,PathBuf),String>{
    quarantine_selected_with_context(source,vault,operation_id,at,selected,max_entries,max_bytes,None)
}
/// Internal caller can persist bounded application/audit linkage before moving.
pub(crate) fn quarantine_selected_with_context(source:&Path,vault:&Path,operation_id:&str,at:i64,
    selected:&BackupManifest,max_entries:usize,max_bytes:u64,context:Option<&[u8]>)->Result<(usize,PathBuf),String>{
    if context.is_some_and(|c|c.is_empty()||c.len()>16*1024){return Err("quarantine context outside bounds".into());}
    validate_capture_id(operation_id)?;
    validate_backup_limits(max_entries,max_bytes)?;
    selected.validate(max_entries,max_bytes)?;
    if selected.entries.is_empty()||selected.entries.len()>MAX_SELECTED_FILES{return Err("quarantine requires 1 to 100 selected files".into());}
    let (source,vault)=validate_quarantine_roots(source,vault)?;
    let display=source.to_str().ok_or("non-Unicode quarantine source")?.to_owned();
    if selected.root_display!=display{return Err("selected preview root changed".into());}
    let manifest=BackupManifest::new("payload".into(),at,display,selected.entries.clone(),max_entries,max_bytes)?;
    let mut parents=BTreeSet::new();
    for entry in &manifest.entries{
        protect_internal_path(&entry.relative)?;
        for (i,_) in entry.relative.match_indices('/'){parents.insert(&entry.relative[..i]);}
        #[cfg(windows)]
        if context.is_some(){crate::migration_metadata::ensure_plain_metadata(&checked_file_path(&source,&entry.relative)?)?;}
        verify_single_entry(&source,entry)?;
    }
    if parents.len()+manifest.entries.len()>max_entries{return Err("quarantine payload entry cap exceeded".into());}
    let encoded=serde_json::to_vec(&manifest).map_err(|e|e.to_string())?;
    if encoded.len()>MAX_MANIFEST_BYTES{return Err("quarantine manifest cap exceeded".into());}
    // Same-volume rename does not duplicate content; reserve metadata overhead.
    let mut metadata_only=manifest.clone();
    for e in &mut metadata_only.entries{e.bytes=0;}
    ensure_capacity(&vault,&metadata_only)?;
    checked_dir(&source)?;checked_dir(&vault)?;
    let audit=create_new_dir(&vault.join(operation_id))?;
    let mut moved=0usize;
    let result=(||->Result<PathBuf,String>{
        let payload=create_new_dir(&audit.join("payload"))?;
        let files=create_new_dir(&payload.join("files"))?;
        write_verified_new(&audit.join("plan.json"),&encoded)?;
        if let Some(context)=context{write_verified_new(&audit.join("residual-context.json"),context)?;}
        for (index,entry) in manifest.entries.iter().enumerate(){
            #[cfg(windows)]
            if context.is_some(){crate::migration_metadata::ensure_plain_metadata(&checked_file_path(&source,&entry.relative)?)?;}
            verify_single_entry(&source,entry)?;
            make_parents(&files,&entry.relative)?;
            let current=checked_file_path(&source,&entry.relative)?;
            let destination=checked_file_path(&files,&entry.relative)?;
            let journal=serde_json::to_vec(entry).map_err(|e|e.to_string())?;
            write_verified_new(&audit.join(format!("pending-{index}.json")),&journal)?;
            move_staged_no_replace(&current,&destination)?;
            moved+=1;
            verify_single_entry(&files,entry)?;
            write_verified_new(&audit.join(format!("applied-{index}.json")),&journal)?;
        }
        verify_file_set(&files,&manifest,max_entries)?;
        write_verified_new(&payload.join("manifest.json"),&encoded)?;
        write_verified_new(&payload.join("complete"),hex(&Sha256::digest(&encoded)).as_bytes())?;
        let receipt=serde_json::to_vec(&serde_json::json!({"operation_id":operation_id,"moved_count":moved,
            "scope":"explicit_same_volume_quarantine_no_delete"})).map_err(|e|e.to_string())?;
        write_verified_new(&audit.join("receipt.json"),&receipt)?;
        Ok(payload)
    })();
    result.map(|payload|(moved,payload)).map_err(|e|format!("quarantine incomplete: {e}; {moved} files moved; audit {}",audit.display()))
}
