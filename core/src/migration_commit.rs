//! Switch a verified migration copy into the original path using a junction.
//! No deletion, no overwrite, no claim of atomicity or reclaimed storage.
#![cfg(windows)]
use crate::{
    backup_capture::{write_verified_new,MAX_MANIFEST_BYTES},backup_io::open_read,
    junction::{create_secure_junction,verify_secure_junction,ntfs_directory},
    junction_move::move_directory_no_replace,
    migration_prepare::PreparedMigration,migration_tree::observe_migration_tree,
};
use serde::{Serialize,Deserialize};
use std::{fs,io::{Read,ErrorKind},path::{Path,PathBuf}};

#[derive(Debug,Clone,Serialize,Deserialize,PartialEq,Eq)]
#[serde(deny_unknown_fields)]
pub struct MigrationCommitReceipt{
    pub operation_id:String,
    pub original:PathBuf,
    pub target:PathBuf,
    pub retained_original:PathBuf,
    pub audit:PathBuf,
}
fn missing(path:&Path)->Result<(),String>{
    match fs::symlink_metadata(path){
        Err(e) if e.kind()==ErrorKind::NotFound=>Ok(()),
        Ok(_)=>Err(format!("migration path already exists: {}",path.display())),
        Err(e)=>Err(e.to_string()),
    }
}
pub(crate) fn validate_prepared(p:&PreparedMigration,at:i64,max_entries:usize,max_bytes:u64)->Result<(),String>{
    let audit=ntfs_directory(&p.audit)?;
    let source=ntfs_directory(&p.source)?;
    let data=ntfs_directory(&p.data)?;
    if audit!=p.audit||source!=p.source||data!=p.data||data.parent()!=Some(audit.as_path()){
        return Err("migration prepared paths changed".into());
    }
    let expected=serde_json::to_vec(&serde_json::json!({"operation_id":p.id,"source":source,"target":data,
        "files":p.evidence.manifest.entries,"directories":p.evidence.directories,"scope":"prepared_verified_copy_no_switch"})).map_err(|e|e.to_string())?;
    let mut actual=Vec::new();
    open_read(&audit.join("prepared.json"))?.take((MAX_MANIFEST_BYTES+1) as u64).read_to_end(&mut actual).map_err(|e|e.to_string())?;
    if actual!=expected||actual.len()>MAX_MANIFEST_BYTES{return Err("migration preparation receipt changed".into());}
    let original=observe_migration_tree(&source,&p.id,at,max_entries,max_bytes)?;
    if !original.same_layout(&p.evidence)||original.observation!=p.evidence.observation{
        return Err("migration source changed after preparation".into());
    }
    let copied=observe_migration_tree(&data,&p.id,at,max_entries,max_bytes)?;
    if !copied.same_layout(&p.evidence){return Err("migration target changed after preparation".into());}
    Ok(())
}
/// Trusted, in-memory PreparedMigration and a separate explicit user confirmation
/// are required; persisted receipt is not filesystem authorization.
pub fn commit_migration(prepared:&PreparedMigration,at:i64,max_entries:usize,max_bytes:u64)->Result<MigrationCommitReceipt,String>{
    commit_with_move(prepared,at,max_entries,max_bytes,move_directory_no_replace)
}
fn commit_with_move<F>(p:&PreparedMigration,at:i64,max_entries:usize,max_bytes:u64,mut move_dir:F)->Result<MigrationCommitReceipt,String>
where F:FnMut(&Path,&Path,Option<&Path>)->Result<(),String>{
    validate_prepared(p,at,max_entries,max_bytes)?;
    let parent=ntfs_directory(p.source.parent().ok_or("missing original parent")?)?;
    let stage=parent.join(format!("appnest-junction-{}",p.id));
    let retained=parent.join(format!("appnest-migration-original-{}",p.id));
    missing(&stage)?;missing(&retained)?;
    let receipt=MigrationCommitReceipt{operation_id:p.id.clone(),original:p.source.clone(),
        target:p.data.clone(),retained_original:retained.clone(),audit:p.audit.clone()};
    let serialized=serde_json::to_vec(&receipt).map_err(|e|e.to_string())?;
    write_verified_new(&p.audit.join("switch-pending.json"),&serialized)?;
    let security=p.evidence.security.get("").ok_or("missing original security evidence")?;
    let result=(||->Result<(),String>{
        create_secure_junction(&p.source,&stage,&p.data,security)?;
        validate_prepared(p,at,max_entries,max_bytes)?;
        // Preserve the original tree first. Source/destination share the
        // original parent, and the primitive cannot replace a name.
        if let Err(error)=move_dir(&p.source,&retained,None){
            if missing(&p.source).is_ok()&&observe_migration_tree(&retained,&p.id,at,max_entries,max_bytes).is_ok_and(|e|e.same_layout(&p.evidence)){
                let rollback=move_dir(&retained,&p.source,None);
                return Err(format!("original rename failed: {error}; original restore: {rollback:?}"));
            }
            return Err(format!("original rename failed: {error}; no unverified rollback attempted"));
        }
        let checked=observe_migration_tree(&retained,&p.id,at,max_entries,max_bytes);
        if !checked.as_ref().is_ok_and(|e|e.same_layout(&p.evidence)){
            let why=checked.err().unwrap_or("retained original differs".into());
            let rollback=if missing(&p.source).is_ok(){move_dir(&retained,&p.source,None)}else{Err("original name occupied".into())};
            return Err(format!("{why}; original restore: {rollback:?}"));
        }
        let switched=verify_secure_junction(&stage,&p.data,security)
            .and_then(|_|move_dir(&stage,&p.source,Some(&p.data)));
        if let Err(error)=switched{
            let rollback=if missing(&p.source).is_ok(){move_dir(&retained,&p.source,None)}else{Err("original name occupied; no overwrite attempted".into())};
            return Err(format!("junction switch failed: {error}; original restore: {rollback:?}"));
        }
        verify_secure_junction(&p.source,&p.data,security)?;
        write_verified_new(&p.audit.join("switch-complete.json"),&serialized)?;
        Ok(())
    })();
    result.map(|_|receipt).map_err(|e|{
        let message=format!("migration switch incomplete: {e}; original {}, retained {}, staged link {}, audit {}",
            p.source.display(),retained.display(),stage.display(),p.audit.display());
        let _=write_verified_new(&p.audit.join("switch-error.txt"),message.as_bytes());
        message
    })
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::{migration_prepare::prepare_migration,migration_tree::observe_migration_tree};
    #[test]
    fn failed_second_rename_restores_original_and_preserves_clone(){
        let temp=tempfile::tempdir().unwrap();
        let source=temp.path().join("source");let vault=temp.path().join("vault");
        fs::create_dir(&source).unwrap();fs::create_dir(&vault).unwrap();
        fs::write(source.join("data"),b"fixture").unwrap();
        let preview=observe_migration_tree(&source,"preview",1,20,1024).unwrap();
        let p=prepare_migration(&source,&vault,"fault",2,&preview,20,1024).unwrap();
        let mut calls=0;
        let result=commit_with_move(&p,3,20,1024,|from,to,link|{
            calls+=1;
            if calls==2{return Err("synthetic second rename failure".into());}
            move_directory_no_replace(from,to,link)
        });
        assert!(result.is_err());assert_eq!(calls,3);
        assert_eq!(fs::read(source.join("data")).unwrap(),b"fixture");
        assert_eq!(fs::read(p.target().join("data")).unwrap(),b"fixture");
        assert!(!p.audit().join("switch-complete.json").exists());
        assert!(p.audit().join("switch-error.txt").exists());
        fs::remove_dir(temp.path().join("appnest-junction-fault")).unwrap();
    }
}