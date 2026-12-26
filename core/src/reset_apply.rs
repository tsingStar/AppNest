//! Coordinated application-bound restore of known baseline files. Unknown extra
//! entries are never removed. This is a bounded, non-atomic multi-step operation;
//! each underlying step retains its own audit and partial progress is explicit.
#![cfg(windows)]
use crate::{
    backup_manifest::{validate_capture_id,validate_backup_relative,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES},
    restore_plan::{RestoreChange,RestoreDisposition},
    restore_preview::preview_original_location,
    restore_missing::restore_missing,
    conflict_prepare::{select_exact_conflicts,verify_single_entry,prepare_conflicts},
    conflict_commit::commit_prepared_conflicts,
    backup_io::checked_file_path,migration_metadata::ensure_plain_metadata,selected_content::protect_internal_path,
};
use serde::Serialize;
use std::path::Path;

#[derive(Debug,Clone,PartialEq,Eq,Serialize)]
pub struct ResetPlan{
    pub missing:Vec<String>,pub conflicts:Vec<String>,pub protected_extra:usize,
}
#[derive(Debug,Serialize)]
pub struct ResetOutcome{
    pub status:String,pub restored_missing:usize,pub replaced_conflicts:usize,
    pub protected_extra:usize,pub missing_audit:Option<String>,pub conflict_audit:Option<String>,
    pub error:Option<String>,
}
/// Full fresh comparison from the native trusted preview, not renderer paths.
/// Unsupported alias/type conflicts require independent manual attention.
pub fn plan_reset(expected:&[RestoreChange])->Result<ResetPlan,String>{
    if expected.len()>MAX_BACKUP_ENTRIES*2{return Err("reset plan exceeds bound".into());}
    let mut missing=Vec::new();let mut conflicts=Vec::new();let mut protected_extra=0;
    for row in expected{
        validate_backup_relative(&row.relative)?;
        match row.disposition{
            RestoreDisposition::MissingCandidate=>{
                protect_internal_path(&row.relative)?;
                if row.current.is_some()||row.backup.as_ref().is_none_or(|b|b.relative!=row.relative){return Err("invalid missing baseline entry".into());}
                missing.push(row.relative.clone());
            }
            RestoreDisposition::Conflict=>{
                protect_internal_path(&row.relative)?;
                if let (Some(want),Some(old))=(&row.backup,&row.current){
                    if want.relative==row.relative&&old.relative==row.relative&&want!=old{conflicts.push(row.relative.clone());continue;}
                }
                return Err("存在路径、类型或大小写冲突；统一重置不会尝试替换，请手工处理".into());
            }
            RestoreDisposition::ExtraProtected=>protected_extra+=1,
            RestoreDisposition::Unchanged=>{},
        }
    }
    if missing.len()>100||conflicts.len()>20{return Err("统一重置最多100个缺失和20个精确冲突；请分批处理".into());}
    if missing.is_empty()&&conflicts.is_empty(){return Err("没有可还原的文件变化".into());}
    Ok(ResetPlan{missing,conflicts,protected_extra})
}
fn projected_after_missing(expected:&[RestoreChange],current:&[RestoreChange])->bool{
    // Ignore only protected extras (including our new audit files); every
    // baseline file must match its original evidence, or the expected newly
    // restored content. Do not proceed if any baseline file changed meanwhile.
    let mut expected=expected.iter().filter(|r|r.disposition!=RestoreDisposition::ExtraProtected).cloned().collect::<Vec<_>>();
    for row in &mut expected{
        if row.disposition==RestoreDisposition::MissingCandidate{
            row.disposition=RestoreDisposition::Unchanged;row.current=row.backup.clone();
        }
    }
    current.iter().filter(|r|r.disposition!=RestoreDisposition::ExtraProtected).eq(expected.iter())
}
/// Caller obtains one native confirmation listing all candidate files up front.
/// guard() rechecks application identity/root and the verified recorded digest
/// before each step; it is not a substitute for underlying no-overwrite checks.
/// Error before writes is Err; an error after an attempted step is an explicit
/// incomplete outcome with its expected audit path, not a false success count.
pub fn apply_reset<F>(vault:&Path,id:&str,target:&Path,operation:&str,at:i64,expected:&[RestoreChange],mut guard:F)->Result<ResetOutcome,String>
where F:FnMut()->Result<(),String>{
    validate_capture_id(operation)?;
    let missing_id=format!("{operation}-missing");
    let conflict_id=format!("{operation}-conflict");
    let preview_id=format!("{operation}-preview");
    validate_capture_id(&missing_id)?;validate_capture_id(&conflict_id)?;validate_capture_id(&preview_id)?;
    let plan=plan_reset(expected)?;
    guard()?;
    let current=preview_original_location(vault,id,target,&preview_id,at,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
    if current!=expected{return Err("基线差异已变化，请重新生成预览".into());}
    // Fail before any write if the known conflicting originals cannot be
    // safely read as exact single-link normal files.
    if !plan.conflicts.is_empty(){
        for (_,old) in select_exact_conflicts(expected)?{ensure_plain_metadata(&checked_file_path(target,&old.relative)?)?;verify_single_entry(target,&old)?;}
    }
    let mut out=ResetOutcome{status:"incomplete".into(),restored_missing:0,replaced_conflicts:0,
        protected_extra:plan.protected_extra,missing_audit:None,conflict_audit:None,error:None};
    let attempted=(||->Result<(),String>{
        if !plan.missing.is_empty(){
            guard()?;
            out.missing_audit=Some(target.join(format!("appnest-restore-{missing_id}")).display().to_string());
            let (count,audit)=restore_missing(vault,id,target,&missing_id,at,expected,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
            out.restored_missing=count;out.missing_audit=Some(audit.display().to_string());
        }
        if !plan.conflicts.is_empty(){
            guard()?;
            let refreshed=preview_original_location(vault,id,target,&preview_id,at,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
            if !projected_after_missing(expected,&refreshed){return Err("已有文件状态变化，未执行未完成的冲突替换".into());}
            for (_,old) in select_exact_conflicts(&refreshed)?{ensure_plain_metadata(&checked_file_path(target,&old.relative)?)?;}
            out.conflict_audit=Some(target.join(format!("appnest-conflict-{conflict_id}")).display().to_string());
            let prepared=prepare_conflicts(vault,id,target,&conflict_id,at,&refreshed,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
            guard()?;
            for (_,old) in select_exact_conflicts(&refreshed)?{ensure_plain_metadata(&checked_file_path(target,&old.relative)?)?;}
            let (count,audit)=commit_prepared_conflicts(prepared,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
            out.replaced_conflicts=count;out.conflict_audit=Some(audit.display().to_string());
        }
        guard()?;
        let final_plan=preview_original_location(vault,id,target,&preview_id,at,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
        if final_plan.iter().any(|r|matches!(r.disposition,RestoreDisposition::MissingCandidate|RestoreDisposition::Conflict)){
            return Err("最终核验仍有基线差异，请重新生成预览".into());
        }
        out.status="verified".into();
        Ok(())
    })();
    if let Err(e)=attempted{out.error=Some(e);}
    Ok(out)
}
