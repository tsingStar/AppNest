//! Read-only original-location comparison. Neither display paths nor this result
//! authorize any write, overwrite or deletion. Revalidate before execution.
use crate::backup_io::disjoint_roots;
use crate::backup_manifest::{validate_capture_id,validate_backup_limits};
use crate::backup_verify::verify_backup;
use crate::current_content::observe_current_content;
use crate::monitor::validate_scan_root;
use crate::restore_plan::{plan_restore,RestoreChange};
use std::path::Path;

pub fn preview_original_location(vault:&Path,id:&str,target:&Path,observation_id:&str,at:i64,
    max_entries:usize,max_bytes:u64)->Result<Vec<RestoreChange>,String>{
    validate_capture_id(id)?;
    validate_capture_id(observation_id)?;
    validate_backup_limits(max_entries,max_bytes)?;
    let vault=validate_scan_root(vault)?;
    let target=validate_scan_root(target)?;
    disjoint_roots(&vault,&target)?;
    let backup=verify_backup(&vault,id,max_entries,max_bytes)?;
    let current=observe_current_content(&target,observation_id,at,max_entries,max_bytes)?;
    if verify_backup(&vault,id,max_entries,max_bytes)?!=backup{return Err("backup changed during preview".into());}
    plan_restore(&backup,&current,max_entries,max_bytes)
}
