//! Return live migrated data to its original physical directory without
//! deleting the destination, retained original, or verified archived junction.
#![cfg(windows)]
use crate::{
    backup_capture::{write_verified_new,MAX_MANIFEST_BYTES},backup_io::open_read,backup_manifest::{validate_capture_id,validate_backup_relative},
    junction::{ntfs_directory,verify_secure_junction},junction_move::move_directory_no_replace,
    migration_commit::{MigrationCommitReceipt,validate_prepared},
    migration_prepare::{PreparedMigration,prepare_return_copy},
    migration_security::security_description,migration_tree::{MigrationEvidence,observe_migration_tree},
};
use std::{fs,io::{ErrorKind,Read},path::{Path,PathBuf}};

#[derive(Debug)]
pub struct CommittedMigration{receipt:MigrationCommitReceipt,link_security:String}
impl CommittedMigration{
    pub fn record(&self)->&MigrationCommitReceipt{&self.receipt}
}
#[derive(Debug)]
pub struct PreparedReturn{committed:CommittedMigration,copy:PreparedMigration}
impl PreparedReturn{
    pub fn original(&self)->&Path{&self.committed.receipt.original}
    pub fn target(&self)->&Path{&self.committed.receipt.target}
    pub fn audit(&self)->&Path{self.copy.audit()}
    pub fn file_count(&self)->usize{self.copy.file_count()}
    pub fn archived_link_hint(&self)->Result<PathBuf,String>{Ok(self.original().parent().ok_or("missing original parent")?.join(format!("appnest-return-link-{}",self.copy.id)))}
}
fn read_receipt(audit:&Path)->Result<MigrationCommitReceipt,String>{
    let mut bytes=Vec::new();
    open_read(&audit.join("switch-complete.json"))?.take((MAX_MANIFEST_BYTES+1) as u64).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
    if bytes.len()>MAX_MANIFEST_BYTES{return Err("migration receipt exceeds cap".into());}
    serde_json::from_slice(&bytes).map_err(|e|e.to_string())
}
fn original_child(path:&Path)->Result<PathBuf,String>{
    if !path.is_absolute(){return Err("original link must be absolute".into());}
    let parent=ntfs_directory(path.parent().ok_or("missing original parent")?)?;
    let name=path.file_name().and_then(|n|n.to_str()).ok_or("invalid original link name")?;
    validate_backup_relative(name)?;
    Ok(parent.join(name))
}
/// Read only the migration record's child name, never use an arbitrary path from
/// the record. Both the audit and physical parent have been explicitly chosen.
pub fn return_original_candidate(audit:&Path,parent:&Path)->Result<PathBuf,String>{
    let audit=ntfs_directory(audit)?;
    let parent=ntfs_directory(parent)?;
    let receipt=read_receipt(&audit)?;
    validate_capture_id(&receipt.operation_id)?;
    let name=receipt.original.file_name().and_then(|n|n.to_str()).ok_or("invalid recorded link child")?;
    validate_backup_relative(name)?;
    let original=parent.join(name);
    if receipt.audit!=audit||receipt.original!=original{return Err("record does not match the explicitly chosen original parent".into());}
    Ok(original)
}

///
/// Both original link and audit directory must come from explicit trusted native
/// selection. The target is derived only as the audit's fixed physical child.
pub fn load_committed_migration(original:&Path,audit:&Path)->Result<CommittedMigration,String>{
    let original=original_child(original)?;
    let audit=ntfs_directory(audit)?;
    let receipt=read_receipt(&audit)?;
    validate_capture_id(&receipt.operation_id)?;
    let parent=original.parent().ok_or("missing original parent")?;
    let retained=parent.join(format!("appnest-migration-original-{}",receipt.operation_id));
    let target=ntfs_directory(&audit.join("data"))?;
    if audit.file_name().and_then(|n|n.to_str())!=Some(format!("appnest-migration-{}",receipt.operation_id).as_str())||
        receipt.original!=original||receipt.audit!=audit||receipt.target!=target||receipt.retained_original!=retained{
        return Err("committed migration receipt does not match explicitly chosen roots".into());
    }
    let retained=ntfs_directory(&retained)?;
    let link_security=security_description(&retained)?;
    verify_secure_junction(&original,&target,&link_security)?;
    let committed=CommittedMigration{receipt,link_security};
    validate_committed(&committed)?;
    Ok(committed)
}
pub(crate) fn validate_committed(c:&CommittedMigration)->Result<(),String>{
    let r=&c.receipt;
    if read_receipt(&ntfs_directory(&r.audit)?)?!=*r{return Err("committed migration receipt changed".into());}
    if security_description(&ntfs_directory(&r.retained_original)?)?!=c.link_security{return Err("retained original permissions changed".into());}
    verify_secure_junction(&r.original,&r.target,&c.link_security)
}
pub fn preview_return(committed:&CommittedMigration,id:&str,at:i64,max_entries:usize,max_bytes:u64)->Result<MigrationEvidence,String>{
    validate_committed(committed)?;
    observe_migration_tree(&committed.receipt.target,id,at,max_entries,max_bytes)
}
/// Separately confirmed copy of current data, including modifications made after
/// migration. Source remains untouched until a subsequent return switch.
pub fn prepare_return(committed:CommittedMigration,id:&str,at:i64,preview:&MigrationEvidence,max_entries:usize,max_bytes:u64)->Result<PreparedReturn,String>{
    validate_committed(&committed)?;
    let r=&committed.receipt;
    let parent=ntfs_directory(r.original.parent().ok_or("missing original parent")?)?;
    let copy=prepare_return_copy(&r.target,&parent,id,at,preview,max_entries,max_bytes)?;
    Ok(PreparedReturn{committed,copy})
}
fn missing(path:&Path)->Result<(),String>{
    match fs::symlink_metadata(path){Err(e) if e.kind()==ErrorKind::NotFound=>Ok(()),
        Ok(_)=>Err(format!("return path already exists: {}",path.display())),Err(e)=>Err(e.to_string())}
}
/// Returns the native physical original path, keeping all safety copies. A
/// failure never deletes or overwrites a different path.
pub fn commit_return(p:&PreparedReturn,at:i64,max_entries:usize,max_bytes:u64)->Result<PathBuf,String>{
    commit_return_with_move(p,at,max_entries,max_bytes,move_directory_no_replace)
}
fn commit_return_with_move<F>(p:&PreparedReturn,at:i64,max_entries:usize,max_bytes:u64,mut move_dir:F)->Result<PathBuf,String>
where F:FnMut(&Path,&Path,Option<&Path>)->Result<(),String>{
    validate_committed(&p.committed)?;
    validate_prepared(&p.copy,at,max_entries,max_bytes)?;
    let r=&p.committed.receipt;
    let parent=ntfs_directory(r.original.parent().ok_or("missing original parent")?)?;
    let archived_link=parent.join(format!("appnest-return-link-{}",p.copy.id));
    missing(&archived_link)?;
    let record=serde_json::to_vec(&serde_json::json!({"operation_id":p.copy.id,"original":r.original,"live_target":r.target,
        "retained_original":r.retained_original,"archived_link":archived_link,"return_audit":p.copy.audit})).map_err(|e|e.to_string())?;
    write_verified_new(&p.copy.audit.join("return-pending.json"),&record)?;
    let result=(||->Result<(),String>{
        verify_secure_junction(&r.original,&r.target,&p.committed.link_security)?;
        if let Err(error)=move_dir(&r.original,&archived_link,Some(&r.target)){
            if missing(&r.original).is_ok()&&verify_secure_junction(&archived_link,&r.target,&p.committed.link_security).is_ok(){
                let rollback=move_dir(&archived_link,&r.original,Some(&r.target));
                return Err(format!("link rename failed: {error}; link restore: {rollback:?}"));
            }
            return Err(format!("link rename failed: {error}; no unverified rollback attempted"));
        }
        let installed=verify_secure_junction(&archived_link,&r.target,&p.committed.link_security)
            .and_then(|_|move_dir(&p.copy.data,&r.original,None));
        if let Err(error)=installed{
            let rollback=if missing(&r.original).is_ok(){move_dir(&archived_link,&r.original,Some(&r.target))}
                else{Err("original name occupied; no overwrite attempted".into())};
            return Err(format!("return switch failed: {error}; link restore: {rollback:?}"));
        }
        let original=observe_migration_tree(&r.original,&p.copy.id,at,max_entries,max_bytes)?;
        if !original.same_layout(&p.copy.evidence){return Err("returned directory changed during switch; preserve all copies".into());}
        write_verified_new(&p.copy.audit.join("return-complete.json"),&record)?;
        Ok(())
    })();
    result.map(|_|r.original.clone()).map_err(|e|{
        let message=format!("return incomplete: {e}; original {}, live target {}, archived link {}, audit {}",
            r.original.display(),r.target.display(),archived_link.display(),p.copy.audit.display());
        let _=write_verified_new(&p.copy.audit.join("return-error.txt"),message.as_bytes());message
    })
}
#[cfg(test)]
mod tests{
    use super::*;
    use crate::{migration_commit::commit_migration,migration_prepare::prepare_migration};
    #[test]
    fn failed_return_second_move_restores_exact_original_junction(){
        let temp=tempfile::tempdir().unwrap();
        let source=temp.path().join("source");let vault=temp.path().join("vault");
        fs::create_dir(&source).unwrap();fs::create_dir(&vault).unwrap();
        fs::write(source.join("file"),b"original").unwrap();
        let p=prepare_migration(&source,&vault,"migrate",2,&observe_migration_tree(&source,"preview",1,20,1024).unwrap(),20,1024).unwrap();
        let receipt=commit_migration(&p,3,20,1024).unwrap();
        fs::write(source.join("file"),b"live data").unwrap();
        let c=load_committed_migration(&source,&receipt.audit).unwrap();
        let preview=preview_return(&c,"preview-back",4,20,1024).unwrap();
        let p=prepare_return(c,"back-fault",5,&preview,20,1024).unwrap();
        let mut calls=0;
        let result=commit_return_with_move(&p,6,20,1024,|from,to,link|{
            calls+=1;if calls==2{return Err("synthetic return second-move failure".into());}
            move_directory_no_replace(from,to,link)
        });
        assert!(result.is_err());assert_eq!(calls,3);
        assert!(load_committed_migration(&source,&receipt.audit).is_ok());
        assert_eq!(fs::read(source.join("file")).unwrap(),b"live data");
        assert_eq!(fs::read(p.copy.target().join("file")).unwrap(),b"live data");
        assert!(!p.audit().join("return-complete.json").exists());
        assert!(p.audit().join("return-error.txt").exists());
        fs::remove_dir(&source).unwrap();
    }
}