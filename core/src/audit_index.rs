//! Bounded read-only inspection of named AppNest receipt files. Presence is
//! not cryptographic verification and never grants access to recorded paths.
use crate::monitor::validate_scan_root;
use serde::Serialize;
use std::{fs,io::ErrorKind,path::Path};

#[derive(Debug,Serialize)]
pub struct AuditFileHint{pub name:String,pub bytes:Option<u64>,pub protected:bool}
#[derive(Debug,Serialize)]
pub struct AuditFolderHint{pub root_display:String,pub receipts:Vec<AuditFileHint>}
const NAMES:&[&str]=&[
    "manifest.json","complete","plan.json","receipt.json","restore_receipt.json","prepared.json","residual-context.json",
    "switch-pending.json","switch-complete.json","switch-error.txt",
    "return-pending.json","return-complete.json","return-error.txt",
    "release-pending.json","release-complete.json","release-error.txt",
];
pub fn inspect_audit_folder(root:&Path)->Result<AuditFolderHint,String>{
    let root=validate_scan_root(root)?;
    let root_display=root.to_str().ok_or("non-Unicode audit directory")?.to_owned();
    let mut receipts=Vec::new();
    for name in NAMES{
        match fs::symlink_metadata(root.join(name)){
            Ok(meta)=>{
                #[cfg(windows)]
                let reparse={use std::os::windows::fs::MetadataExt;meta.file_attributes()&0x400!=0};
                #[cfg(not(windows))]
                let reparse=meta.file_type().is_symlink();
                let protected=reparse||!meta.is_file();
                receipts.push(AuditFileHint{name:(*name).to_owned(),bytes:(!protected).then_some(meta.len()),protected});
            }
            Err(e) if e.kind()==ErrorKind::NotFound=>{},
            Err(e)=>return Err(e.to_string()),
        }
    }
    Ok(AuditFolderHint{root_display,receipts})
}