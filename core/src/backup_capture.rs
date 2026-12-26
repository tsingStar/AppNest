//! Explicit, bounded file-content capture into a new directory. A complete marker
//! is not permission to restore, delete, or overwrite anything. No atomic tree
//! snapshot, ACL/ADS, empty-directory or hard-link preservation. Concurrent
//! hostile parent-path changes require stronger isolation than these checks.
use crate::backup_io::{copy_verified,disjoint_roots,open_new,hash_reader,hex};
use crate::backup_manifest::{BackupManifest,BackupEntry,validate_backup_relative,validate_capture_id,validate_backup_limits};
use crate::monitor::{scan_directory,validate_scan_root};
use sha2::{Digest,Sha256};
use std::fs;
use std::io::{Write,Seek,SeekFrom};
use std::path::{Path,PathBuf,Component};

pub const MAX_MANIFEST_BYTES: usize = 16*1024*1024;

pub(crate) fn relative_name(path:&Path)->Result<String,String>{
    let mut parts=Vec::new();
    for component in path.components(){
        match component {
            Component::Normal(name)=>parts.push(name.to_str().ok_or("non-Unicode backup path")?),
            _=>return Err("unsafe relative backup path".into()),
        }
    }
    let name=parts.join("/");
    validate_backup_relative(&name)?;
    Ok(name)
}

pub(crate) fn checked_dir(path:&Path)->Result<PathBuf,String>{
    let canonical=validate_scan_root(path)?;
    if canonical!=path{return Err("backup directory identity changed".into());}
    Ok(canonical)
}

pub(crate) fn create_new_dir(path:&Path)->Result<PathBuf,String>{
    fs::create_dir(path).map_err(|e|e.to_string())?;
    checked_dir(path)
}

pub(crate) fn make_parents(root:&Path,relative:&str)->Result<(),String>{
    let mut path=root.to_owned();
    let mut pieces=relative.split('/').peekable();
    while let Some(part)=pieces.next(){
        if pieces.peek().is_none(){break;}
        checked_dir(&path)?;
        path.push(part);
        match fs::create_dir(&path){
            Ok(())=>{},
            Err(e) if e.kind()==std::io::ErrorKind::AlreadyExists=>{},
            Err(e)=>return Err(e.to_string()),
        }
        checked_dir(&path)?;
    }
    Ok(())
}

pub(crate) fn write_verified_new(path:&Path,bytes:&[u8])->Result<(),String>{
    let expected=hex(&Sha256::digest(bytes));
    checked_dir(path.parent().ok_or("missing backup parent")?)?;
    let mut file=open_new(path)?;
    file.write_all(bytes).map_err(|e|e.to_string())?;
    file.sync_all().map_err(|e|e.to_string())?;
    file.seek(SeekFrom::Start(0)).map_err(|e|e.to_string())?;
    let (n,actual)=hash_reader(&mut file,bytes.len() as u64)?;
    if n!=bytes.len() as u64||actual!=expected{return Err("backup metadata read-back mismatch".into());}
    Ok(())
}

/// Both roots must be explicitly selected by a trusted caller; preview and user
/// confirmation are a separate UI responsibility. A failure may leave a new,
/// incomplete directory, never overwritten or automatically removed.
pub fn capture_backup(source:&Path,vault:&Path,id:&str,at:i64,max_entries:usize,max_bytes:u64)
    ->Result<BackupManifest,String>{
    validate_capture_id(id)?;
    validate_backup_limits(max_entries,max_bytes)?;
    let source=validate_scan_root(source)?;
    let vault=validate_scan_root(vault)?;
    disjoint_roots(&source,&vault)?;
    let before=scan_directory(&source,max_entries)?;
    if before.root!=source{return Err("backup source changed before capture".into());}
    let display=source.to_str().ok_or("non-Unicode source root")?.to_owned();
    let mut planned=Vec::new();
    for (relative,stamp) in &before.files{
        if stamp.modified.is_none(){return Err("missing source modified time".into());}
        planned.push((relative_name(relative)?,stamp.clone()));
    }
    let preview=BackupManifest::new(id.into(),at,display.clone(),
        planned.iter().map(|(name,stamp)|BackupEntry{relative:name.clone(),bytes:stamp.bytes,sha256:"0".repeat(64)}).collect(),
        max_entries,max_bytes)?;
    if serde_json::to_vec(&preview).map_err(|e|e.to_string())?.len()>MAX_MANIFEST_BYTES{
        return Err("backup manifest metadata cap exceeded".into());
    }
    crate::backup_capacity::ensure_capacity(&vault,&preview)?;
    checked_dir(&source)?;
    checked_dir(&vault)?;
    let target=create_new_dir(&vault.join(id))?;
    let contents=create_new_dir(&target.join("files"))?;
    let mut entries=Vec::new();
    for (name,stamp) in planned{
        make_parents(&contents,&name)?;
        entries.push(copy_verified(&source,&contents,&name,stamp.bytes,stamp.modified)?);
    }
    if before!=scan_directory(&source,max_entries)? {
        return Err("source observation changed during backup; capture remains incomplete".into());
    }
    let manifest=BackupManifest::new(id.into(),at,display,entries,max_entries,max_bytes)?;
    let encoded=serde_json::to_vec(&manifest).map_err(|e|e.to_string())?;
    if encoded.len()>MAX_MANIFEST_BYTES{return Err("backup manifest metadata cap exceeded".into());}
    checked_dir(&target)?;
    write_verified_new(&target.join("manifest.json"),&encoded)?;
    let marker=hex(&Sha256::digest(&encoded));
    // Marker is written only after all file and manifest read-back checks succeed.
    write_verified_new(&target.join("complete"),marker.as_bytes())?;
    Ok(manifest)
}
