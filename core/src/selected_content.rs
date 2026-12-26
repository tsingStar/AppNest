//! Read-only selected-file hash preview; never establishes ownership.
use crate::{backup_capture::relative_name,backup_io::{checked_file_path,open_read,hash_reader,verify_handle_path},
    backup_manifest::{BackupEntry,BackupManifest,validate_backup_limits,validate_capture_id},monitor::validate_scan_root,
    restore_move::ensure_single_link};
use std::{fs,path::{Path,PathBuf}};
pub const MAX_SELECTED_FILES:usize=100;
pub(crate) fn protect_internal_path(relative:&str)->Result<(),String>{
    let top=relative.split('/').next().unwrap_or("").to_lowercase();
    if ["appnest-restore-","appnest-conflict-","appnest-quarantine-"].iter().any(|p|top.starts_with(p)){
        return Err("AppNest audit directory is protected".into());
    }
    Ok(())
}
pub fn observe_selected_files(root:&Path,selected:&[PathBuf],id:&str,at:i64,max_entries:usize,max_bytes:u64)->Result<BackupManifest,String>{
    validate_capture_id(id)?;validate_backup_limits(max_entries,max_bytes)?;
    if selected.is_empty()||selected.len()>MAX_SELECTED_FILES||selected.len()>max_entries{
        return Err("explicitly select 1 to 100 files within the cap".into());
    }
    let root=validate_scan_root(root)?;
    let display=root.to_str().ok_or("non-Unicode selection root")?.to_owned();
    let mut planned=Vec::new();
    for path in selected{
        if !path.is_absolute(){return Err("selected file must be absolute".into());}
        let parent=validate_scan_root(path.parent().ok_or("missing selected file parent")?)?;
        if !parent.starts_with(&root){return Err("selected file outside approved root".into());}
        let full=parent.join(path.file_name().ok_or("invalid selected filename")?);
        let relative=relative_name(full.strip_prefix(&root).map_err(|e|e.to_string())?)?;
        protect_internal_path(&relative)?;
        let file=open_read(&full)?;
        ensure_single_link(&file)?;
        let meta=file.metadata().map_err(|e|e.to_string())?;
        let modified=meta.modified().map_err(|e|e.to_string())?;
        planned.push((BackupEntry{relative,bytes:meta.len(),sha256:"0".repeat(64)},modified));
    }
    BackupManifest::new(id.into(),at,display.clone(),planned.iter().map(|p|p.0.clone()).collect(),max_entries,max_bytes)?;
    let mut entries=Vec::new();
    for (mut entry,modified) in planned{
        let path=checked_file_path(&root,&entry.relative)?;
        let mut file=open_read(&path)?;
        ensure_single_link(&file)?;
        let before=file.metadata().map_err(|e|e.to_string())?;
        if before.len()!=entry.bytes||before.modified().ok()!=Some(modified){return Err("selected file metadata changed".into());}
        let (bytes,sha)=hash_reader(&mut file,entry.bytes)?;
        let after=file.metadata().map_err(|e|e.to_string())?;
        if bytes!=entry.bytes||after.len()!=entry.bytes||after.modified().ok()!=Some(modified)||
            fs::symlink_metadata(&path).map_err(|e|e.to_string())?.modified().ok()!=Some(modified){
            return Err("selected file changed during preview".into());
        }
        verify_handle_path(&file,&path)?;
        entry.sha256=sha;entries.push(entry);
    }
    BackupManifest::new(id.into(),at,display,entries,max_entries,max_bytes)
}
