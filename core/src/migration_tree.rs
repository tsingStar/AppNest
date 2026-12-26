//! Read-only evidence for simple app data directory migration. No copy or move.
#![cfg(windows)]
use crate::{
    backup_capture::relative_name,backup_manifest::{BackupManifest,validate_backup_limits},
    current_content::observe_current_content,junction::ntfs_directory,
    migration_metadata::ensure_plain_metadata,migration_security::security_description,monitor::{scan_directory,Observation},
};
use std::{collections::{BTreeMap,BTreeSet},fs,os::windows::fs::MetadataExt,path::{Path,PathBuf},time::SystemTime};

#[derive(Debug,Clone,PartialEq,Eq)]
pub struct MigrationEvidence{
    pub manifest:BackupManifest,
    pub directories:Vec<String>,
    pub(crate) observation:Observation,
    pub(crate) attributes:BTreeMap<String,u32>,
    pub(crate) security:BTreeMap<String,String>,
    pub(crate) modified:BTreeMap<String,SystemTime>,
}
impl MigrationEvidence{
    pub fn same_contents(&self,other:&Self)->bool{
        self.directories==other.directories&&self.manifest.entries==other.manifest.entries
    }
    pub(crate) fn same_layout(&self,other:&Self)->bool{self.same_contents(other)&&self.attributes==other.attributes&&self.security==other.security&&self.modified==other.modified}
}
fn lower(path:&Path)->Result<PathBuf,String>{
    Ok(PathBuf::from(path.to_str().ok_or("non-Unicode directory")?.to_lowercase()))
}
/// User-facing root preflight, not a grant to manipulate other system resources.
/// The application's own temporary/staging directories may still be internally verified.
pub fn validate_migration_source(source:&Path)->Result<PathBuf,String>{
    let source=ntfs_directory(source)?;
    let candidate=lower(&source)?;
    for (var,block_descendants) in [("SystemRoot",true),("WINDIR",true),("ProgramFiles",true),
        ("ProgramFiles(x86)",true),("ProgramData",true),("USERPROFILE",false),("APPDATA",false),("LOCALAPPDATA",false)]{
        if let Some(raw)=std::env::var_os(var){
            if let Ok(root)=fs::canonicalize(PathBuf::from(raw)){
                let root=lower(&root)?;
                if root.starts_with(&candidate)||(block_descendants&&candidate.starts_with(&root)){
                    return Err(format!("migration of protected or broad system directory is not supported: {var}"));
                }
            }
        }
    }
    if source.components().any(|c|{
        let name=c.as_os_str().to_string_lossy().to_lowercase();
        ["appnest-migration-","appnest-junction-","appnest-restore-","appnest-quarantine-","appnest-conflict-"]
          .iter().any(|prefix|name.starts_with(prefix))
    }){return Err("AppNest staging and audit directories are not migration sources".into());}
    Ok(source)
}

fn collect_shape(root:&Path,max_entries:usize)->Result<(Vec<String>,BTreeSet<String>,BTreeMap<String,u32>,BTreeMap<String,String>,BTreeMap<String,SystemTime>),String>{
    ensure_plain_metadata(root)?;
    let mut stack=vec![root.to_path_buf()];
    let mut all=BTreeMap::new();
    let mut attrs=BTreeMap::new();
    attrs.insert(String::new(),fs::symlink_metadata(root).map_err(|e|e.to_string())?.file_attributes());
    let mut modified=BTreeMap::from([(String::new(),fs::symlink_metadata(root).map_err(|e|e.to_string())?.modified().map_err(|e|e.to_string())?)]);
    let root_security=security_description(root)?;
    let mut security_bytes=root_security.len();
    let mut security=BTreeMap::from([(String::new(),root_security)]);
    let mut dirs=Vec::new();
    let mut files=BTreeSet::new();
    while let Some(current)=stack.pop(){
        // Revalidate each directory and its ancestors before reading entries.
        ntfs_directory(&current)?;
        for entry in fs::read_dir(&current).map_err(|e|e.to_string())?{
            let path=entry.map_err(|e|e.to_string())?.path();
            if all.len()>=max_entries{return Err("migration tree exceeds entry cap".into());}
            let name=relative_name(path.strip_prefix(root).map_err(|e|e.to_string())?)?;
            if all.insert(name.to_lowercase(),name.clone()).is_some(){return Err("case-insensitive migration path collision".into());}
            ensure_plain_metadata(&path)?;
            let meta=fs::symlink_metadata(&path).map_err(|e|e.to_string())?;
            attrs.insert(name.clone(),meta.file_attributes());
            modified.insert(name.clone(),meta.modified().map_err(|e|e.to_string())?);
            let descriptor=security_description(&path)?;security_bytes=security_bytes.checked_add(descriptor.len()).ok_or("security metadata size overflow")?;
            if security_bytes>16*1024*1024{return Err("migration security metadata cap exceeded".into());}
            security.insert(name.clone(),descriptor);
            if meta.is_dir(){dirs.push(name);stack.push(path);}
            else if meta.is_file(){files.insert(name);}
            else{return Err("unsupported migration resource".into());}
        }
    }
    dirs.sort();
    Ok((dirs,files,attrs,security,modified))
}
/// Uses actual unnamed-file SHA256 and all directory names, including empty
/// directories. Rejects special metadata that cannot be preserved by this path.
/// Results are not a live lock or proof of resource ownership.
pub fn observe_migration_tree(root:&Path,id:&str,at:i64,max_entries:usize,max_bytes:u64)->Result<MigrationEvidence,String>{
    validate_backup_limits(max_entries,max_bytes)?;
    let root=ntfs_directory(root)?;
    let before=scan_directory(&root,max_entries)?;
    let (directories,files,attributes,security,modified)=collect_shape(&root,max_entries)?;
    let manifest=observe_current_content(&root,id,at,max_entries,max_bytes)?;
    let hashed:BTreeSet<_>=manifest.entries.iter().map(|e|e.relative.clone()).collect();
    if hashed!=files||before!=scan_directory(&root,max_entries)?||
        (directories.clone(),files,attributes.clone(),security.clone(),modified.clone())!=collect_shape(&root,max_entries)?{
        return Err("migration tree changed while observing".into());
    }
    Ok(MigrationEvidence{manifest,directories,observation:before,attributes,security,modified})
}