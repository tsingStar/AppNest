//! Post-uninstall residual candidates, not ownership or completion proof.
//! Only unchanged recorded baseline files may be selected in this workflow;
//! changed/extra data, shared roots, special metadata and audit files protect.
#![cfg(windows)]
use crate::{
    storage::{Store,AppContentBaseline},
    backup_manifest::{BackupEntry,BackupManifest,validate_capture_id,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES},
    backup_io::checked_file_path,
    migration_metadata::ensure_plain_metadata,
    conflict_prepare::verify_single_entry,
    restore_preview::preview_original_location,
    restore_plan::RestoreDisposition,
    selected_content::{protect_internal_path,MAX_SELECTED_FILES},
    quarantine::quarantine_selected_with_context,
};
use serde::Serialize;
use std::{collections::BTreeSet,path::{Path,PathBuf}};
#[derive(Debug,Clone,Serialize)]
pub struct ResidualPreview {
    pub operation_id:String,pub capture_id:String,pub root_display:String,
    pub matching_total:usize,pub missing:usize,pub protected_changes:usize,
    pub not_previewed:usize,pub candidates:Vec<(String,u64)>,
}
pub struct ResidualEvidence {
    operation_id:String,record:AppContentBaseline,entries:Vec<BackupEntry>,summary:ResidualPreview,
}
impl ResidualEvidence {
    pub fn summary(&self)->&ResidualPreview{&self.summary}
    pub fn baseline(&self)->&AppContentBaseline{&self.record}
    pub fn operation_id(&self)->&str{&self.operation_id}
    /// Renderer may select only explicit indices into stored bounded evidence.
    pub fn selection(&self,indices:&[usize],id:&str,at:i64)->Result<BackupManifest,String>{
        if indices.is_empty()||indices.len()>MAX_SELECTED_FILES{return Err("请选择1至100个已预览的残留候选".into());}
        let mut seen=BTreeSet::new();let mut selected=Vec::new();
        for &i in indices{
            if !seen.insert(i){return Err("重复的残留候选".into());}
            selected.push(self.entries.get(i).ok_or("残留候选索引无效")?.clone());
        }
        BackupManifest::new(id.into(),at,self.record.root_display.clone(),selected,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)
    }
}
fn plain_entry(root:&Path,entry:&BackupEntry)->Result<(),String>{
    protect_internal_path(&entry.relative)?;
    let top=entry.relative.split('/').next().unwrap_or("").to_lowercase();
    if ["appnest-migration-","appnest-return-","appnest-junction-","appnest-release-"].iter().any(|p|top.starts_with(p)){
        return Err("AppNest audit path remains protected".into());
    }
    let path=checked_file_path(root,&entry.relative)?;
    ensure_plain_metadata(&path)?;
    verify_single_entry(root,entry)?;
    Ok(())
}
/// guard verifies old keys absent and scope still appropriate; native caller
/// must obtain user confirmation before reading the recorded directories.
pub fn observe_residual<F>(store:&Store,operation:&str,capture_id:&str,at:i64,mut guard:F)->Result<ResidualEvidence,String>
where F:FnMut(&AppContentBaseline)->Result<(),String>{
    let metadata=store.uninstall_baseline_metadata(operation,capture_id).map_err(|e|e.to_string())?;
    guard(&metadata)?;
    let record=store.verify_uninstall_baseline(operation,capture_id).map_err(|e|e.to_string())?;
    if record!=metadata{return Err("historical baseline changed during preview".into());}
    let root=Path::new(&record.root_display);let vault=Path::new(&record.vault_display);
    let plan=preview_original_location(vault,capture_id,root,"residual-preview",at,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
    let (mut matching_total,mut missing,mut protected_changes,mut not_previewed)=(0,0,0,0);
    let mut entries=Vec::new();
    for row in plan{
        match row.disposition{
            RestoreDisposition::Unchanged=>{
                matching_total+=1;
                let entry=row.backup.ok_or("invalid unchanged residual entry")?;
                if entries.len()>=MAX_SELECTED_FILES{not_previewed+=1;continue;}
                if plain_entry(root,&entry).is_ok(){entries.push(entry);}else{protected_changes+=1;}
            }
            RestoreDisposition::MissingCandidate=>missing+=1,
            RestoreDisposition::Conflict|RestoreDisposition::ExtraProtected=>protected_changes+=1,
        }
    }
    guard(&record)?;
    let summary=ResidualPreview{operation_id:operation.into(),capture_id:capture_id.into(),root_display:record.root_display.clone(),
        matching_total,missing,protected_changes,not_previewed,candidates:entries.iter().map(|e|(e.relative.clone(),e.bytes)).collect()};
    Ok(ResidualEvidence{operation_id:operation.into(),record,entries,summary})
}
/// Native caller explicitly confirms indices, paths and a separate same-volume
/// vault. Never uses arbitrary renderer paths or claims the owner of any file.
pub fn apply_residual<F>(store:&Store,evidence:&ResidualEvidence,indices:&[usize],vault:&Path,id:&str,at:i64,mut guard:F)->Result<(usize,PathBuf),String>
where F:FnMut(&AppContentBaseline)->Result<(),String>{
    validate_capture_id(id)?;
    let selected=evidence.selection(indices,id,at)?;
    guard(&evidence.record)?;
    let record=store.verify_uninstall_baseline(&evidence.operation_id,&evidence.record.capture_id).map_err(|e|e.to_string())?;
    if record!=evidence.record{return Err("historical baseline changed; refresh residual preview".into());}
    let root=Path::new(&record.root_display);
    // Recheck exact content, ordinary metadata and single-link status for all
    // explicitly selected candidates after original registry absence is checked.
    for entry in &selected.entries{plain_entry(root,entry)?;}
    guard(&record)?;
    let context=serde_json::to_vec(&serde_json::json!({
        "uninstall_operation_id":evidence.operation_id,"capture_id":record.capture_id,
        "registration_id":record.registration_id,"root_id":record.root_id,
        "manifest_sha256":record.manifest_sha256,"scope":"explicit_unchanged_baseline_candidates_not_ownership"
    })).map_err(|e|e.to_string())?;
    quarantine_selected_with_context(root,vault,id,at,&selected,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES,Some(&context))
}
