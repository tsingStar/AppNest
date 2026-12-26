//! Prepare exact conflicting ordinary files for a separately confirmed commit.
//! Current originals and desired backup bytes are both verified in a new audit
//! directory. No existing target file moves or changes during preparation.
use crate::{
    backup_capacity::ensure_capacity,
    backup_capture::{checked_dir,create_new_dir,make_parents,write_verified_new},
    backup_io::{checked_file_path,copy_verified,copy_verified_into_conflict_stage,disjoint_roots,hash_reader,open_read,verify_handle_path},
    backup_manifest::{validate_backup_limits,validate_capture_id,BackupEntry,BackupManifest},
    backup_verify::{verify_backup,verify_file_set},
    monitor::validate_scan_root,
    restore_move::ensure_single_link,
    restore_plan::{RestoreChange,RestoreDisposition},
    restore_preview::preview_original_location,
};
use std::{path::{Path,PathBuf},time::SystemTime};

pub const MAX_CONFLICT_APPLY:usize=20;

pub struct PreparedConflicts{
    pub(crate) vault:PathBuf,
    pub(crate) id:String,
    pub(crate) target:PathBuf,
    pub(crate) audit:PathBuf,
    pub(crate) desired:BackupManifest,
    pub(crate) original:BackupManifest,
}
impl PreparedConflicts{
    pub fn audit_directory(&self)->&Path{&self.audit}
    pub fn target_directory(&self)->&Path{&self.target}
    pub fn count(&self)->usize{self.desired.entries.len()}
}

/// Only exact same path with differing data. Alias, prefix and unknown extra
/// conflicts stay protected; a change observation is never ownership proof.
pub fn select_exact_conflicts(expected:&[RestoreChange])->Result<Vec<(BackupEntry,BackupEntry)>,String>{
    let eligible:Vec<_>=expected.iter().filter_map(|r|{
        if r.disposition!=RestoreDisposition::Conflict{return None;}
        let desired=r.backup.as_ref()?;
        let original=r.current.as_ref()?;
        if desired.relative!=r.relative||desired.relative!=original.relative||desired==original{return None;}
        Some((desired.clone(),original.clone()))
    }).collect();
    if eligible.is_empty()||eligible.len()>MAX_CONFLICT_APPLY{return Err("prepare requires 1 to 20 exact file conflicts".into());}
    Ok(eligible)
}

/// Exact path, single link, expected length and digest. Reject changed files.
pub(crate) fn verify_single_entry(root:&Path,entry:&BackupEntry)->Result<SystemTime,String>{
    let path=checked_file_path(root,&entry.relative)?;
    let mut file=open_read(&path)?;
    ensure_single_link(&file)?;
    let before=file.metadata().map_err(|e|e.to_string())?;
    let modified=before.modified().map_err(|e|e.to_string())?;
    if before.len()!=entry.bytes{return Err("conflict size changed".into());}
    let (bytes,hash)=hash_reader(&mut file,entry.bytes)?;
    let after=file.metadata().map_err(|e|e.to_string())?;
    if bytes!=entry.bytes||hash!=entry.sha256||after.len()!=entry.bytes||after.modified().ok()!=Some(modified){
        return Err("conflict content changed".into());
    }
    verify_handle_path(&file,&path)?;
    Ok(modified)
}

pub fn prepare_conflicts(vault:&Path,id:&str,target:&Path,operation_id:&str,at:i64,
    expected:&[RestoreChange],max_entries:usize,max_bytes:u64)->Result<PreparedConflicts,String>{
    validate_capture_id(operation_id)?;
    validate_capture_id(id)?;
    validate_backup_limits(max_entries,max_bytes)?;
    let vault=validate_scan_root(vault)?;
    let target=validate_scan_root(target)?;
    disjoint_roots(&vault,&target)?;
    let fresh=preview_original_location(&vault,id,&target,operation_id,at,max_entries,max_bytes)?;
    if fresh!=expected{return Err("conflict preview changed; create a new preview".into());}
    let pairs=select_exact_conflicts(&fresh)?;
    let backup=verify_backup(&vault,id,max_entries,max_bytes)?;
    let source=checked_dir(&vault.join(id).join("files"))?;
    let display=target.to_str().ok_or("non-Unicode target")?.to_owned();
    let desired=BackupManifest::new(operation_id.into(),at,display.clone(),pairs.iter().map(|p|p.0.clone()).collect(),max_entries,max_bytes)?;
    let original=BackupManifest::new(operation_id.into(),at,display.clone(),pairs.iter().map(|p|p.1.clone()).collect(),max_entries,max_bytes)?;
    let mut combined=Vec::new();
    for (prefix,manifest) in [("incoming",&desired),("original_copy",&original)]{
        combined.extend(manifest.entries.iter().map(|entry|BackupEntry{relative:format!("{prefix}/{}",entry.relative),..entry.clone()}));
    }
    let capacity=BackupManifest::new(operation_id.into(),at,display,combined,max_entries,max_bytes)?;
    ensure_capacity(&target,&capacity)?;
    let stage_name=format!("appnest-conflict-{operation_id}");
    let stage_key=stage_name.to_lowercase();
    for entry in &backup.entries{
        let key=entry.relative.to_lowercase();
        if key==stage_key||key.starts_with(&(stage_key.clone()+"/")){return Err("conflict audit path overlaps backup".into());}
    }
    let mut staged=Vec::new();
    for (want,old) in &pairs{
        if !backup.entries.contains(want){return Err("backup changed since preview".into());}
        // All exact targets are preflighted before creating the audit directory.
        staged.push((want.clone(),old.clone(),verify_single_entry(&source,want)?,verify_single_entry(&target,old)?));
    }
    let audit=create_new_dir(&target.join(stage_name))?;
    let result=(||->Result<(),String>{
        let incoming=create_new_dir(&audit.join("incoming"))?;
        let originals=create_new_dir(&audit.join("original_copy"))?;
        create_new_dir(&audit.join("displaced"))?;
        let plan=serde_json::to_vec(&serde_json::json!({"capture_id":id,"desired":&desired,"original":&original})).map_err(|e|e.to_string())?;
        write_verified_new(&audit.join("plan.json"),&plan)?;
        for (want,old,want_time,old_time) in staged{
            make_parents(&incoming,&want.relative)?;
            make_parents(&originals,&old.relative)?;
            if copy_verified(&source,&incoming,&want.relative,want.bytes,Some(want_time))?!=want ||
                copy_verified_into_conflict_stage(&target,&originals,&old.relative,old.bytes,Some(old_time))?!=old {
                return Err("prepared file differs from expected content".into());
            }
        }
        verify_file_set(&incoming,&desired,max_entries)?;
        verify_file_set(&originals,&original,max_entries)?;
        if verify_backup(&vault,id,max_entries,max_bytes)?!=backup{return Err("backup changed in staging".into());}
        for old in &original.entries{verify_single_entry(&target,old)?;}
        write_verified_new(&audit.join("prepared.json"),&plan)?;
        Ok(())
    })();
    result.map_err(|e|format!("conflict preparation incomplete: {e}; audit {}",audit.display()))?;
    Ok(PreparedConflicts{vault,id:id.into(),target,audit,desired,original})
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::restore_plan::plan_restore;
    fn entry(name:&str,digest:char)->BackupEntry{BackupEntry{relative:name.into(),bytes:1,sha256:digest.to_string().repeat(64)}}
    fn m(entries:Vec<BackupEntry>)->BackupManifest{
        BackupManifest::new("fixture".into(),1,"display".into(),entries,100,1024).unwrap()
    }
    #[test]fn only_exact_content_conflicts_eligible(){
        let backup=m(vec![entry("same.txt",'a'),entry("case.txt",'a'),entry("prefix/file",'a')]);
        let current=m(vec![entry("same.txt",'b'),entry("CASE.txt",'b'),entry("prefix",'b'),entry("extra",'a')]);
        let plan=plan_restore(&backup,&current,100,1024).unwrap();
        let pairs=select_exact_conflicts(&plan).unwrap();
        assert_eq!(pairs.len(),1);assert_eq!(pairs[0].0.relative,"same.txt");
        let over:(Vec<_>,Vec<_>)=(0..21).map(|i|(entry(&format!("f{i}"),'a'),entry(&format!("f{i}"),'b'))).unzip();
        assert!(select_exact_conflicts(&plan_restore(&m(over.0),&m(over.1),100,1024).unwrap()).is_err());
    }
}
