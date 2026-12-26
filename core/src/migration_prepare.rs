//! Securely clone a bounded, verified simple NTFS directory tree into a fresh
//! destination. No source rename, link creation, deletion or overwrite here.
#![cfg(windows)]
use crate::{
    backup_capacity::ensure_capacity,backup_capture::{write_verified_new,MAX_MANIFEST_BYTES},
    backup_io::{checked_file_path,disjoint_roots,hash_reader,hex,open_read,verify_handle_path},
    backup_manifest::{validate_capture_id,BackupEntry},junction::ntfs_directory,
    migration_metadata::ensure_plain_metadata,migration_security::{secure_new_directory,secure_new_file},
    migration_tree::{observe_migration_tree,validate_migration_source,MigrationEvidence},
    restore_move::ensure_single_link,
};
use sha2::{Digest,Sha256};
use std::{fs::{FileTimes,OpenOptions},io::{Read,Write,Seek,SeekFrom},os::windows::{fs::{MetadataExt,OpenOptionsExt},ffi::OsStrExt},path::{Path,PathBuf}};

#[derive(Debug)]
pub struct PreparedMigration{
    pub(crate) source:PathBuf,
    pub(crate) audit:PathBuf,
    pub(crate) data:PathBuf,
    pub(crate) id:String,
    pub(crate) evidence:MigrationEvidence,
}
impl PreparedMigration{
    pub fn source(&self)->&Path{&self.source}
    pub fn audit(&self)->&Path{&self.audit}
    pub fn target(&self)->&Path{&self.data}
    pub fn file_count(&self)->usize{self.evidence.manifest.entries.len()}
    pub fn retained_original_hint(&self)->Result<PathBuf,String>{
        Ok(self.source.parent().ok_or("missing source parent")?.join(format!("appnest-migration-original-{}",self.id)))
    }
}
fn expected_security<'a>(e:&'a MigrationEvidence,name:&str)->Result<&'a str,String>{
    e.security.get(name).map(String::as_str).ok_or("missing migration security evidence".into())
}
fn finish_metadata(path:&Path,name:&str,e:&MigrationEvidence)->Result<(),String>{
    let attrs=*e.attributes.get(name).ok_or("missing migration attribute evidence")?;
    let modified=*e.modified.get(name).ok_or("missing migration modification time")?;
    let file=OpenOptions::new().access_mode(0x100|0x80).share_mode(7)
        .custom_flags(0x00200000|0x02000000).open(path).map_err(|e|e.to_string())?;
    verify_handle_path(&file,path)?;
    if file.metadata().map_err(|e|e.to_string())?.file_attributes()&0x400!=0{return Err("new migration object became a reparse point".into());}
    let mut wide:Vec<u16>=path.as_os_str().encode_wide().collect();
    if wide.contains(&0){return Err("invalid migration metadata path".into());}
    wide.push(0);
    #[link(name="kernel32")]
    extern "system"{fn SetFileAttributesW(path:*const u16,attributes:u32)->i32;}
    let flags=attrs&(0x20|0x2000);
    if unsafe{SetFileAttributesW(wide.as_ptr(),if flags==0{0x80}else{flags})}==0{
        return Err(std::io::Error::last_os_error().to_string());
    }
    file.set_times(FileTimes::new().set_modified(modified)).map_err(|e|e.to_string())?;
    let actual=file.metadata().map_err(|e|e.to_string())?;
    if actual.file_attributes()!=attrs||actual.modified().map_err(|e|e.to_string())?!=modified{
        return Err("target migration attribute or time verification failed".into());
    }
    Ok(())
}
fn copy_one(source:&Path,data:&Path,entry:&BackupEntry,e:&MigrationEvidence)->Result<(),String>{
    let current=checked_file_path(source,&entry.relative)?;
    let target=checked_file_path(data,&entry.relative)?;
    ensure_plain_metadata(&current)?;
    let mut from=open_read(&current)?;
    ensure_single_link(&from)?;
    let metadata=from.metadata().map_err(|err|err.to_string())?;
    let modified=*e.modified.get(&entry.relative).ok_or("missing source modified time")?;
    let attrs=*e.attributes.get(&entry.relative).ok_or("missing source attributes")?;
    if metadata.len()!=entry.bytes||metadata.modified().ok()!=Some(modified)||metadata.file_attributes()!=attrs{
        return Err("source file changed since migration preview".into());
    }
    let mut to=secure_new_file(&from,&target,expected_security(e,&entry.relative)?)?;
    let mut digest=Sha256::new();let mut bytes=0u64;let mut buf=[0u8;64*1024];
    loop{
        let n=from.read(&mut buf).map_err(|err|err.to_string())?;
        if n==0{break;}
        bytes=bytes.checked_add(n as u64).ok_or("migration byte count overflow")?;
        if bytes>entry.bytes{return Err("source file grew during migration copy".into());}
        digest.update(&buf[..n]);to.write_all(&buf[..n]).map_err(|err|err.to_string())?;
    }
    if bytes!=entry.bytes||hex(&digest.finalize())!=entry.sha256{return Err("source content changed during migration copy".into());}
    verify_handle_path(&from,&current)?;
    verify_handle_path(&to,&target)?;
    to.sync_all().map_err(|err|err.to_string())?;
    to.seek(SeekFrom::Start(0)).map_err(|err|err.to_string())?;
    let (copied,hash)=hash_reader(&mut to,entry.bytes)?;
    if copied!=entry.bytes||hash!=entry.sha256{return Err("migration copy readback mismatch".into());}
    drop(to);drop(from);
    finish_metadata(&target,&entry.relative,e)
}
/// Read-only source and destination validation before asking for a tree preview.
pub fn validate_migration_roots(source:&Path,destination_parent:&Path)->Result<(PathBuf,PathBuf),String>{
    let source=validate_migration_source(source)?;
    let destination_parent=ntfs_directory(destination_parent)?;
    disjoint_roots(&source,&destination_parent)?;
    Ok((source,destination_parent))
}
/// The trusted caller explicitly confirms these exact roots and the read-only
/// preview. All original files stay in place. The completed data directory
/// contains ordinary content, layout, supported attrs, mtime and owner/group/DACL.
/// Does not claim SACL, creation/access time or arbitrary metadata preservation.
pub fn prepare_migration(source:&Path,destination_parent:&Path,id:&str,at:i64,preview:&MigrationEvidence,
    max_entries:usize,max_bytes:u64)->Result<PreparedMigration,String>{
    let (source,destination_parent)=validate_migration_roots(source,destination_parent)?;
    prepare_copy(&source,&destination_parent,id,at,preview,max_entries,max_bytes,"appnest-migration")
}
// Internal caller has verified the exact live Junction and explicit roots;
// clone only to a newly named child, which may share the original parent.
pub(crate) fn prepare_return_copy(source:&Path,destination_parent:&Path,id:&str,at:i64,preview:&MigrationEvidence,
    max_entries:usize,max_bytes:u64)->Result<PreparedMigration,String>{
    prepare_copy(source,destination_parent,id,at,preview,max_entries,max_bytes,"appnest-migration-return")
}
pub(crate) fn prepare_archive_copy(source:&Path,destination_parent:&Path,id:&str,at:i64,preview:&MigrationEvidence,
    max_entries:usize,max_bytes:u64)->Result<PreparedMigration,String>{
    prepare_copy(source,destination_parent,id,at,preview,max_entries,max_bytes,"appnest-migration-archive")
}
fn prepare_copy(source:&Path,destination_parent:&Path,id:&str,at:i64,preview:&MigrationEvidence,
    max_entries:usize,max_bytes:u64,prefix:&str)->Result<PreparedMigration,String>{
    validate_capture_id(id)?;
    let source=ntfs_directory(source)?;
    let destination_parent=ntfs_directory(destination_parent)?;
    let audit_name=format!("{prefix}-{id}");
    let audit_path=destination_parent.join(audit_name);
    disjoint_roots(&source,&audit_path)?;
    let fresh=observe_migration_tree(&source,id,at,max_entries,max_bytes)?;
    if fresh.manifest.root_display!=preview.manifest.root_display||!fresh.same_layout(preview)||fresh.observation!=preview.observation{
        return Err("migration source changed since preview".into());
    }
    ensure_capacity(&destination_parent,&fresh.manifest)?;
    let audit=audit_path;
    let audit=secure_new_directory(&source,&audit,expected_security(&fresh,"")?)?;
    let result=(||->Result<PathBuf,String>{
        let data=secure_new_directory(&source,&audit.join("data"),expected_security(&fresh,"")?)?;
        for name in &fresh.directories{
            let from=source.join(name);
            let to=data.join(name);
            secure_new_directory(&from,&to,expected_security(&fresh,name)?)?;
        }
        for entry in &fresh.manifest.entries{copy_one(&source,&data,entry,&fresh)?;}
        for name in fresh.directories.iter().rev(){finish_metadata(&data.join(name),name,&fresh)?;}
        finish_metadata(&data,"",&fresh)?;
        let current=observe_migration_tree(&source,id,at,max_entries,max_bytes)?;
        if !fresh.same_layout(&current)||fresh.observation!=current.observation{
            return Err("source changed while preparing migration".into());
        }
        let verified=observe_migration_tree(&data,id,at,max_entries,max_bytes)?;
        if !fresh.same_layout(&verified){return Err("migration target tree verification failed".into());}
        let record=serde_json::to_vec(&serde_json::json!({"operation_id":id,"source":source,"target":data,
            "files":fresh.manifest.entries,"directories":fresh.directories,"scope":"prepared_verified_copy_no_switch"})).map_err(|e|e.to_string())?;
        if record.len()>MAX_MANIFEST_BYTES{return Err("migration receipt exceeds metadata cap".into());}
        write_verified_new(&audit.join("prepared.json"),&record)?;
        Ok(data)
    })();
    let data=result.map_err(|e|format!("migration preparation incomplete: {e}; inspect {}",audit.display()))?;
    Ok(PreparedMigration{source,audit,data,id:id.into(),evidence:fresh})
}