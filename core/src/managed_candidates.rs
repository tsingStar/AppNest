//! Bounded, read-only candidate directory hints. Never enumerates a disk or
//! treats a name match as ownership.
#![cfg(windows)]
use crate::{backup_manifest::validate_backup_relative,inventory::App,managed_path::validate_managed_root,junction::ntfs_directory};
use serde::{Serialize,Deserialize};
use std::{collections::BTreeSet,path::{Path,PathBuf}};

#[derive(Clone,Debug,PartialEq,Eq,Serialize,Deserialize)]
pub struct RootSuggestion{pub path_display:String,pub reason:String}
fn component(raw:&str)->Option<String>{
    let raw=raw.trim();
    if raw.contains(['\\','/'])||validate_backup_relative(raw).is_err(){return None;}
    Some(raw.to_owned())
}
pub fn suggest_for_bases(app:&App,bases:&[(String,PathBuf)])->Vec<RootSuggestion>{
    let mut result=Vec::new();let mut seen=BTreeSet::new();
    let raw=app.location.trim();
    let raw=raw.strip_prefix('"').and_then(|s|s.strip_suffix('"')).unwrap_or(raw);
    let install=PathBuf::from(raw);
    let mut names=BTreeSet::new();
    if let Some(name)=component(&app.name){names.insert(name);}
    if install.is_absolute(){
        if let Some(name)=install.file_name().and_then(|x|x.to_str()).and_then(component){names.insert(name);}
    }
    let publisher=component(&app.publisher);
    let mut add=|path:&Path,reason:String|{
        if result.len()>=16{return;}
        // validate_managed_root rejects UNC, links, broad and protected
        // directories before directory contents could ever be examined.
        let Ok(canonical)=validate_managed_root(path) else{return;};
        let Some(display)=canonical.to_str().map(str::to_owned)else{return;};
        if seen.insert(display.to_lowercase()){result.push(RootSuggestion{path_display:display,reason});}
    };
    if install.is_absolute(){add(&install,"登记安装目录（需确认）".into());}
    for (label,base) in bases.iter().take(3){
        let Ok(base)=ntfs_directory(base)else{continue;};
        for name in &names{
            add(&base.join(name),format!("{label} 名称匹配（仅线索）"));
            if let Some(publisher)=&publisher{
                add(&base.join(publisher).join(name),format!("{label} 发布者/名称匹配（仅线索）"));
            }
        }
    }
    result
}
pub fn suggest_for_app(app:&App)->Vec<RootSuggestion>{
    let bases=[("LocalAppData","LOCALAPPDATA"),("AppData","APPDATA"),("ProgramData","ProgramData")]
        .into_iter().filter_map(|(label,key)|std::env::var_os(key).map(|p|(label.to_owned(),PathBuf::from(p)))).collect::<Vec<_>>();
    suggest_for_bases(app,&bases)
}