//! Optional reclaim of the retained old migration copy, only after a separate
//! verified archive on another NTFS volume. Never releases the live target,
//! original junction, unknown files, or retained root itself.
#![cfg(windows)]
use crate::{
    backup_capture::{write_verified_new,MAX_MANIFEST_BYTES},backup_io::open_read,
    backup_manifest::{BackupManifest,BackupEntry},junction::{ntfs_directory,ntfs_volume_serial},
    migration_commit::validate_prepared,migration_prepare::{PreparedMigration,prepare_archive_copy},
    migration_return::{CommittedMigration,validate_committed},
    migration_tree::{MigrationEvidence,observe_migration_tree},
    migration_release_io::{release_file,release_empty_directory},
};
use serde::Deserialize;
use std::{io::Read,path::{Path,PathBuf}};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InitialReceipt{
    operation_id:String,source:PathBuf,target:PathBuf,files:Vec<BackupEntry>,
    directories:Vec<String>,scope:String,
}
#[derive(Debug)]
pub struct PreparedOldRelease{
    committed:CommittedMigration,
    archive:PreparedMigration,
}
impl PreparedOldRelease{
    pub fn old_root(&self)->&Path{&self.committed.record().retained_original}
    pub fn archive(&self)->&Path{self.archive.target()}
    pub fn audit(&self)->&Path{self.archive.audit()}
    pub fn file_count(&self)->usize{self.archive.file_count()}
    pub fn bytes(&self)->u64{self.archive.evidence.manifest.entries.iter().map(|e|e.bytes).sum()}
}
fn check_volumes(c:&CommittedMigration,allow_same_test:bool)->Result<(),String>{
    let r=c.record();
    if !allow_same_test&&ntfs_volume_serial(&r.retained_original)?==ntfs_volume_serial(&r.audit)?{
        return Err("release requires a verified archive on another NTFS volume; same-volume copy cannot reclaim space".into());
    }
    Ok(())
}
fn initial_receipt(c:&CommittedMigration)->Result<InitialReceipt,String>{
    let r=c.record();
    let mut bytes=Vec::new();
    open_read(&r.audit.join("prepared.json"))?.take((MAX_MANIFEST_BYTES+1) as u64).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
    if bytes.len()>MAX_MANIFEST_BYTES{return Err("initial migration receipt exceeds cap".into());}
    let initial:InitialReceipt=serde_json::from_slice(&bytes).map_err(|e|e.to_string())?;
    if initial.operation_id!=r.operation_id||initial.source!=r.original||initial.target!=r.target||initial.scope!="prepared_verified_copy_no_switch"{
        return Err("initial migration receipt does not match verified migration".into());
    }
    Ok(initial)
}
fn preview_inner(c:&CommittedMigration,id:&str,at:i64,max_entries:usize,max_bytes:u64,allow_same_test:bool)->Result<MigrationEvidence,String>{
    validate_committed(c)?;check_volumes(c,allow_same_test)?;
    let r=c.record();let recorded=initial_receipt(c)?;
    let old=ntfs_directory(&r.retained_original)?;
    let evidence=observe_migration_tree(&old,id,at,max_entries,max_bytes)?;
    let initial=BackupManifest::new(id.into(),at,old.display().to_string(),recorded.files,max_entries,max_bytes)?;
    if initial.entries!=evidence.manifest.entries||recorded.directories!=evidence.directories{
        return Err("retained original has new or changed content; no automatic release".into());
    }
    if initial.entries.is_empty(){return Err("retained original has no ordinary file payload to release".into());}
    Ok(evidence)
}
/// Separate explicit read-only inspection of only a verified retained original.
pub fn preview_old_release(c:&CommittedMigration,id:&str,at:i64,max_entries:usize,max_bytes:u64)->Result<MigrationEvidence,String>{
    preview_inner(c,id,at,max_entries,max_bytes,false)
}
pub fn prepare_old_release(c:CommittedMigration,id:&str,at:i64,preview:&MigrationEvidence,max_entries:usize,max_bytes:u64)->Result<PreparedOldRelease,String>{
    prepare_inner(c,id,at,preview,max_entries,max_bytes,false)
}
fn prepare_inner(c:CommittedMigration,id:&str,at:i64,preview:&MigrationEvidence,max_entries:usize,max_bytes:u64,allow_same_test:bool)->Result<PreparedOldRelease,String>{
    let fresh=preview_inner(&c,id,at,max_entries,max_bytes,allow_same_test)?;
    if !fresh.same_layout(preview)||fresh.observation!=preview.observation||fresh.manifest.root_display!=preview.manifest.root_display{
        return Err("old migration copy changed since release preview".into());
    }
    let r=c.record();
    let archive=prepare_archive_copy(&r.retained_original,&r.audit,id,at,&fresh,max_entries,max_bytes)?;
    Ok(PreparedOldRelease{committed:c,archive})
}
/// Must follow separate native confirmation of the exact retained/archived
/// roots. Each old file is checked and removed by its exclusive handle; the
/// equivalent archived file stays open against changes until removal succeeds.
/// The original retained root remains empty with the same owner/group/DACL.
pub fn commit_old_release(prepared:&PreparedOldRelease,at:i64,max_entries:usize,max_bytes:u64)->Result<(usize,u64,PathBuf),String>{
    commit_inner(prepared,at,max_entries,max_bytes,false)
}
fn commit_inner(p:&PreparedOldRelease,at:i64,max_entries:usize,max_bytes:u64,allow_same_test:bool)->Result<(usize,u64,PathBuf),String>{
    let fresh=preview_inner(&p.committed,&p.archive.id,at,max_entries,max_bytes,allow_same_test)?;
    validate_prepared(&p.archive,at,max_entries,max_bytes)?;
    if !fresh.same_layout(&p.archive.evidence)||fresh.observation!=p.archive.evidence.observation{return Err("retained copy or archive changed".into());}
    let old=p.old_root();let archive=p.archive();let audit=p.audit();
    let receipt=serde_json::to_vec(&serde_json::json!({"old_root":old,"verified_archive":archive,"operation_id":p.archive.id,
        "files":p.file_count(),"logical_bytes":p.bytes(),"scope":"explicit_archived_old_copy_release_only"})).map_err(|e|e.to_string())?;
    write_verified_new(&audit.join("release-pending.json"),&receipt)?;
    let mut count=0usize;let mut bytes=0u64;
    let result=(||->Result<(),String>{
        for (i,entry) in fresh.manifest.entries.iter().enumerate(){
            let item=serde_json::to_vec(entry).map_err(|e|e.to_string())?;
            write_verified_new(&audit.join(format!("release-file-pending-{i}.json")),&item)?;
            release_file(old,archive,entry,&fresh)?;
            count+=1;bytes=bytes.checked_add(entry.bytes).ok_or("released byte count overflow")?;
            write_verified_new(&audit.join(format!("release-file-applied-{i}.json")),&item)?;
        }
        for (i,name) in fresh.directories.iter().rev().enumerate(){
            let item=serde_json::to_vec(name).map_err(|e|e.to_string())?;
            write_verified_new(&audit.join(format!("release-dir-pending-{i}.json")),&item)?;
            release_empty_directory(old,archive,name,&fresh)?;
            write_verified_new(&audit.join(format!("release-dir-applied-{i}.json")),&item)?;
        }
        let remaining=observe_migration_tree(old,&p.archive.id,at,max_entries,max_bytes)?;
        if !remaining.manifest.entries.is_empty()||!remaining.directories.is_empty(){
            return Err("old retained root has unexpected remaining files; protected".into());
        }
        validate_committed(&p.committed)?;
        write_verified_new(&audit.join("release-complete.json"),&receipt)?;
        Ok(())
    })();
    result.map(|_|(count,bytes,archive.to_path_buf())).map_err(|e|{
        let message=format!("old-copy release incomplete: {e}; {count} files, {bytes} logical bytes removed; archive {}, audit {}",archive.display(),audit.display());
        let _=write_verified_new(&audit.join("release-error.txt"),message.as_bytes());message
    })
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::{migration_commit::commit_migration,migration_prepare::prepare_migration,
        migration_return::{load_committed_migration,preview_return,prepare_return,commit_return}};
    use std::fs;
    #[test]
    fn verified_old_archive_releases_only_fixture_old_files_and_still_returns_live_data(){
        let temp=tempfile::tempdir().unwrap();
        let source=temp.path().join("source");let vault=temp.path().join("vault");
        fs::create_dir(&source).unwrap();fs::create_dir(&vault).unwrap();
        fs::create_dir(source.join("nested")).unwrap();fs::create_dir(source.join("empty")).unwrap();
        fs::write(source.join("nested/file"),b"old").unwrap();
        let p=prepare_migration(&source,&vault,"move",2,&observe_migration_tree(&source,"preview",1,30,1024).unwrap(),30,1024).unwrap();
        let r=commit_migration(&p,3,30,1024).unwrap();
        fs::write(source.join("nested/file"),b"new live").unwrap();
        let c=load_committed_migration(&source,&r.audit).unwrap();
        // Public API rejects same-volume releases. Only this synthetic internal
        // test permits them to exercise file safety without writing other drives.
        assert!(preview_old_release(&c,"archive",4,30,1024).is_err());
        let preview=preview_inner(&c,"archive",4,30,1024,true).unwrap();
        let release=prepare_inner(c,"archive",5,&preview,30,1024,true).unwrap();
        assert!(commit_old_release(&release,6,30,1024).is_err());
        let (count,bytes,archive)=commit_inner(&release,6,30,1024,true).unwrap();
        assert_eq!((count,bytes),(1,3));
        assert_eq!(fs::read(archive.join("nested/file")).unwrap(),b"old");
        assert!(archive.join("empty").is_dir());
        assert_eq!(fs::read(source.join("nested/file")).unwrap(),b"new live");
        assert!(r.retained_original.is_dir());assert_eq!(fs::read_dir(&r.retained_original).unwrap().count(),0);
        let c=load_committed_migration(&source,&r.audit).unwrap();
        let preview=preview_return(&c,"return",7,30,1024).unwrap();
        let returned=prepare_return(c,"back",8,&preview,30,1024).unwrap();
        commit_return(&returned,9,30,1024).unwrap();
        assert_eq!(fs::read(source.join("nested/file")).unwrap(),b"new live");
        fs::remove_dir(temp.path().join("appnest-return-link-back")).unwrap();
    }
    #[test]
    fn changed_or_unverified_old_archive_never_releases_fixture_files(){
        let temp=tempfile::tempdir().unwrap();
        let source=temp.path().join("source");let vault=temp.path().join("vault");
        fs::create_dir(&source).unwrap();fs::create_dir(&vault).unwrap();
        fs::write(source.join("file"),b"old").unwrap();
        let p=prepare_migration(&source,&vault,"move",2,&observe_migration_tree(&source,"preview",1,30,1024).unwrap(),30,1024).unwrap();
        let r=commit_migration(&p,3,30,1024).unwrap();
        let c=load_committed_migration(&source,&r.audit).unwrap();
        let preview=preview_inner(&c,"archive",4,30,1024,true).unwrap();
        let release=prepare_inner(c,"archive",5,&preview,30,1024,true).unwrap();
        fs::write(release.archive().join("file"),b"bad").unwrap();
        assert!(commit_inner(&release,6,30,1024,true).is_err());
        assert_eq!(fs::read(r.retained_original.join("file")).unwrap(),b"old");
        assert!(!release.audit().join("release-pending.json").exists());
        assert!(release_file(release.old_root(),release.archive(),&preview.manifest.entries[0],&preview).is_err());
        assert_eq!(fs::read(r.retained_original.join("file")).unwrap(),b"old");
        fs::write(r.retained_original.join("unknown"),b"protect").unwrap();
        assert!(preview_inner(&release.committed,"again",7,30,1024,true).is_err());
        assert_eq!(fs::read(r.retained_original.join("unknown")).unwrap(),b"protect");
        fs::remove_dir(&source).unwrap();
    }
}