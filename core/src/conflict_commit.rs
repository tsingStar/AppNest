//! Commit a trusted, separately confirmed exact-conflict preparation.
//! Original files are moved into the audit directory, never deleted. Replacement
//! uses two no-replace moves; the tree is not atomic. Failed second moves attempt
//! no-replace rollback only; original_copy and journal always remain.
use crate::{
    backup_capture::{checked_dir,make_parents,write_verified_new,MAX_MANIFEST_BYTES},
    backup_io::{checked_file_path,disjoint_roots,hash_reader,open_read,verify_handle_path},
    backup_manifest::{BackupEntry,validate_backup_limits},
    backup_verify::{verify_backup,verify_file_set},
    conflict_prepare::{PreparedConflicts,verify_single_entry,MAX_CONFLICT_APPLY},
    restore_move::{ensure_single_link,move_staged_no_replace},
};
use std::{fs,io::Read,path::{Path,PathBuf}};

fn verify_at(path:&Path,entry:&BackupEntry)->Result<(),String>{
    let mut file=open_read(path)?;
    ensure_single_link(&file)?;
    let modified=file.metadata().map_err(|e|e.to_string())?.modified().map_err(|e|e.to_string())?;
    let (n,sha)=hash_reader(&mut file,entry.bytes)?;
    if n!=entry.bytes||sha!=entry.sha256||
        file.metadata().map_err(|e|e.to_string())?.modified().ok()!=Some(modified){
        return Err("conflict file fingerprint changed".into());
    }
    verify_handle_path(&file,path)
}

/// Used for one exact file. The injected move is test-only fault injection via
/// a private generic; production always calls the no-replace Windows primitive.
fn swap_exact<F>(current:&Path,incoming:&Path,displaced:&Path,old:&BackupEntry,new:&BackupEntry,mut mv:F)->Result<(),String>
where F:FnMut(&Path,&Path)->Result<(),String>{
    verify_at(current,old)?;
    verify_at(incoming,new)?;
    mv(current,displaced)?;
    let second=verify_at(displaced,old).and_then(|_|verify_at(incoming,new)).and_then(|_|mv(incoming,current));
    if let Err(error)=second{
        // No-replace move fails if anything appeared at current; never delete it.
        let recovery=match mv(displaced,current){
            Ok(())=>"original moved back without replacement".to_string(),
            Err(e)=>format!("original retained in audit; rollback failed: {e}"),
        };
        return Err(format!("second move failed: {error}; {recovery}"));
    }
    verify_at(current,new)?;
    verify_at(displaced,old)?;
    Ok(())
}

/// Caller must obtain a separate native confirmation after preparation.
pub fn commit_prepared_conflicts(prepared:PreparedConflicts,max_entries:usize,max_bytes:u64)
    ->Result<(usize,PathBuf),String>{
    validate_backup_limits(max_entries,max_bytes)?;
    let PreparedConflicts{vault,id,target,audit,desired,original}=prepared;
    let vault=checked_dir(&vault)?;
    let target=checked_dir(&target)?;
    disjoint_roots(&vault,&target)?;
    if audit.parent()!=Some(target.as_path())||!audit.file_name().and_then(|x|x.to_str()).is_some_and(|n|n.starts_with("appnest-conflict-")){
        return Err("invalid prepared audit root".into());
    }
    let audit=checked_dir(&audit)?;
    desired.validate(max_entries,max_bytes)?;
    original.validate(max_entries,max_bytes)?;
    if desired.entries.is_empty()||desired.entries.len()>MAX_CONFLICT_APPLY||desired.entries.len()!=original.entries.len(){
        return Err("invalid prepared conflict count".into());
    }
    // Only the exact prepared plan from trusted in-memory state is accepted.
    let expected_plan=serde_json::to_vec(&serde_json::json!({"capture_id":&id,"desired":&desired,"original":&original})).map_err(|e|e.to_string())?;
    let mut prepared_handle=open_read(&audit.join("prepared.json"))?;
    let mut stored=Vec::new();
    (&mut prepared_handle).take(MAX_MANIFEST_BYTES as u64+1).read_to_end(&mut stored).map_err(|e|e.to_string())?;
    if stored!=expected_plan{return Err("prepared plan mismatch".into());}
    let backup=verify_backup(&vault,&id,max_entries,max_bytes)?;
    let incoming=checked_dir(&audit.join("incoming"))?;
    let original_copy=checked_dir(&audit.join("original_copy"))?;
    let displaced=checked_dir(&audit.join("displaced"))?;
    if fs::read_dir(&displaced).map_err(|e|e.to_string())?.next().is_some(){
        return Err("displaced folder is not empty; do not retry an interrupted commit".into());
    }
    verify_file_set(&incoming,&desired,max_entries)?;
    verify_file_set(&original_copy,&original,max_entries)?;
    for (want,old) in desired.entries.iter().zip(&original.entries){
        if want.relative!=old.relative||want==old||!backup.entries.contains(want){
            return Err("prepared conflict no longer matches backup".into());
        }
        verify_single_entry(&target,old)?;
    }
    let mut applied=0usize;
    let result=(||->Result<(),String>{
        for (index,(want,old)) in desired.entries.iter().zip(&original.entries).enumerate(){
            verify_single_entry(&target,old)?;
            verify_single_entry(&original_copy,old)?;
            verify_single_entry(&incoming,want)?;
            make_parents(&displaced,&old.relative)?;
            let current_path=checked_file_path(&target,&old.relative)?;
            let incoming_path=checked_file_path(&incoming,&want.relative)?;
            let old_path=checked_file_path(&displaced,&old.relative)?;
            let journal=serde_json::to_vec(&serde_json::json!({"original":old,"desired":want})).map_err(|e|e.to_string())?;
            write_verified_new(&audit.join(format!("pending-{index}.json")),&journal)?;
            swap_exact(&current_path,&incoming_path,&old_path,old,want,move_staged_no_replace)?;
            applied+=1;
            write_verified_new(&audit.join(format!("applied-{index}.json")),&journal)?;
        }
        let receipt=serde_json::to_vec(&serde_json::json!({"capture_id":id,"replaced_count":applied,"scope":"exact_confirmed_conflicts_only"})).map_err(|e|e.to_string())?;
        write_verified_new(&audit.join("receipt.json"),&receipt)?;
        Ok(())
    })();
    result.map_err(|e|format!("conflict replacement incomplete: {e}; {applied} verified; audit {}",audit.display()))?;
    Ok((applied,audit))
}

#[cfg(all(test,windows))]
mod tests{
    use super::*;
    use sha2::{Digest,Sha256};
    fn entry(name:&str,bytes:&[u8])->BackupEntry{
        BackupEntry{relative:name.into(),bytes:bytes.len() as u64,sha256:Sha256::digest(bytes).iter().map(|b|format!("{b:02x}")).collect()}
    }
    #[test] fn simulated_second_move_failure_restores_original_without_overwrite(){
        let temp=tempfile::tempdir().unwrap();
        let root=fs::canonicalize(temp.path()).unwrap();
        let current=root.join("current");let incoming=root.join("incoming");let displaced=root.join("displaced");
        fs::write(&current,b"original").unwrap();fs::write(&incoming,b"desired").unwrap();
        let old=entry("file",b"original");let new=entry("file",b"desired");
        let mut calls=0;
        let result=swap_exact(&current,&incoming,&displaced,&old,&new,|from,to|{
            calls+=1;if calls==2{return Err("injected second move failure".into());}
            move_staged_no_replace(from,to)
        });
        assert!(result.is_err());assert_eq!(calls,3);
        assert_eq!(fs::read(&current).unwrap(),b"original");
        assert_eq!(fs::read(&incoming).unwrap(),b"desired");
        assert!(!displaced.exists());
    }
}
