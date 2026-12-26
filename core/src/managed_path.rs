//! Bounded read-only managed-resource scopes. Unlike migration, app-specific
//! Program Files/ProgramData children may be observed, never auto-deleted.
#![cfg(windows)]
use crate::junction::ntfs_directory;
use std::{fs,path::{Path,PathBuf,Component,Prefix}};
fn lower(path:&Path)->Result<PathBuf,String>{
    Ok(PathBuf::from(path.to_str().ok_or("non-Unicode managed root")?.to_lowercase()))
}
fn local_disk(path:&Path)->bool{
    path.is_absolute()&&matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)|Prefix::VerbatimDisk(_)))
}
pub fn validate_managed_root(root:&Path)->Result<PathBuf,String>{
    let root=ntfs_directory(root)?;
    let candidate=lower(&root)?;
    for (key,block_descendants) in [("SystemRoot",true),("WINDIR",true),("ProgramFiles",false),
        ("ProgramFiles(x86)",false),("ProgramData",false),("USERPROFILE",false),("APPDATA",false),("LOCALAPPDATA",false)]{
        if let Some(raw)=std::env::var_os(key){
            let path=PathBuf::from(raw);
            if !local_disk(&path){continue;}
            if let Ok(known)=fs::canonicalize(path){
                let known=lower(&known)?;
                if known.starts_with(&candidate)||(block_descendants&&candidate.starts_with(&known)){
                    return Err(format!("protected or broad directory is not a managed scope: {key}"));
                }
            }
        }
    }
    if root.components().any(|part|{
        let name=part.as_os_str().to_string_lossy().to_lowercase();
        ["appnest-migration-","appnest-junction-","appnest-return-","appnest-restore-","appnest-conflict-","appnest-quarantine-"]
            .iter().any(|prefix|name.starts_with(prefix))
    }){return Err("AppNest audit and staging directories cannot be managed roots".into());}
    Ok(root)
}