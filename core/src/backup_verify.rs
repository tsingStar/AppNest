//! Read-only verification of a completed backup. Integrity is not authenticity:
//! a party able to replace all content and marker could create new evidence.
use crate::backup_capture::{relative_name,MAX_MANIFEST_BYTES};
use crate::backup_io::{checked_file_path,open_read,hash_reader,hex,verify_handle_path};
use crate::backup_manifest::{BackupManifest,validate_capture_id,validate_backup_limits};
use crate::monitor::{scan_directory,validate_scan_root};
use sha2::{Digest,Sha256};
use std::{fs,io::Read,path::Path,collections::BTreeMap};

fn read_limited(file:&mut fs::File,cap:usize)->Result<Vec<u8>,String>{
    let mut value=Vec::new();
    file.take(cap as u64+1).read_to_end(&mut value).map_err(|e|e.to_string())?;
    if value.len()>cap{return Err("backup metadata cap exceeded".into());}
    Ok(value)
}

/// Only explicit vault/id are authoritative. A verified backup still must be
/// revalidated during restore; neither the marker nor root_display authorizes
/// overwriting any file. Empty directories are not represented or restored.
pub fn verify_backup(vault:&Path,id:&str,max_entries:usize,max_bytes:u64)->Result<BackupManifest,String>{
    validate_capture_id(id)?;
    validate_backup_limits(max_entries,max_bytes)?;
    let vault=validate_scan_root(vault)?;
    let target=vault.join(id);
    if validate_scan_root(&target)?!=target{return Err("backup directory identity changed".into());}
    let mut seen=0;
    for entry in fs::read_dir(&target).map_err(|e|e.to_string())?{
        let name=entry.map_err(|e|e.to_string())?.file_name();
        if !matches!(name.to_str(),Some("files"|"manifest.json"|"complete")){return Err("unexpected capture directory entry".into());}
        seen+=1;
        if seen>3{return Err("unexpected capture directory entry".into());}
    }
    if seen!=3{return Err("incomplete backup: missing files, manifest or marker".into());}
    let files=target.join("files");
    if validate_scan_root(&files)?!=files{return Err("backup files directory identity changed".into());}
    let manifest_path=target.join("manifest.json");
    let marker_path=target.join("complete");
    let mut manifest_handle=open_read(&manifest_path)?;
    let mut marker_handle=open_read(&marker_path)?;
    let encoded=read_limited(&mut manifest_handle,MAX_MANIFEST_BYTES)?;
    let marker=read_limited(&mut marker_handle,64)?;
    let digest=hex(&Sha256::digest(&encoded));
    if marker!=digest.as_bytes(){return Err("backup manifest/complete marker mismatch".into());}
    let manifest:BackupManifest=serde_json::from_slice(&encoded).map_err(|e|e.to_string())?;
    manifest.validate(max_entries,max_bytes)?;
    if manifest.capture_id!=id{return Err("backup capture id mismatch".into());}
    verify_file_set(&files,&manifest,max_entries)?;
    verify_handle_path(&manifest_handle,&manifest_path)?;
    verify_handle_path(&marker_handle,&marker_path)?;
    Ok(manifest)
}

pub(crate) fn verify_file_set(files:&Path,manifest:&BackupManifest,max_entries:usize)->Result<(),String>{
    let before=scan_directory(files,max_entries)?;
    if before.root!=files||before.files.len()!=manifest.entries.len(){return Err("backup files missing or unexpected".into());}
    let mut observed=BTreeMap::new();
    for (path,stamp) in &before.files{
        let name=relative_name(path)?;
        if observed.insert(name,stamp).is_some(){return Err("duplicate observed backup path".into());}
    }
    for entry in &manifest.entries{
        let stamp=observed.get(&entry.relative).ok_or("missing manifest file")?;
        if stamp.bytes!=entry.bytes{return Err("backup size mismatch".into());}
        let path=checked_file_path(files,&entry.relative)?;
        let mut file=open_read(&path)?;
        let metadata=file.metadata().map_err(|e|e.to_string())?;
        if metadata.len()!=entry.bytes||metadata.modified().ok()!=stamp.modified{return Err("backup file changed before verification".into());}
        let (bytes,sha)=hash_reader(&mut file,entry.bytes)?;
        if bytes!=entry.bytes||sha!=entry.sha256{return Err(format!("backup content mismatch: {}",entry.relative));}
        let metadata=file.metadata().map_err(|e|e.to_string())?;
        if metadata.len()!=entry.bytes||metadata.modified().ok()!=stamp.modified{return Err("backup file changed during verification".into());}
        verify_handle_path(&file,&path)?;
    }
    if scan_directory(files,max_entries)?!=before{return Err("backup changed during verification".into());}
    Ok(())
}
