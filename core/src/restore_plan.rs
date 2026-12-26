//! Advisory original-location restore comparison. No file operations and no
//! ownership or overwrite/delete authority. Empty directories are not represented.
use crate::backup_manifest::{BackupManifest,BackupEntry};
use serde::{Deserialize,Serialize};
use std::collections::BTreeMap;
#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
pub enum RestoreDisposition{Unchanged,MissingCandidate,Conflict,ExtraProtected}

#[derive(Debug,Clone,PartialEq,Eq,Serialize,Deserialize)]
pub struct RestoreChange{
    pub relative:String,
    pub disposition:RestoreDisposition,
    pub backup:Option<BackupEntry>,
    pub current:Option<BackupEntry>,
}

fn prefix_conflict<'a>(key:&str,current:&BTreeMap<String,&'a BackupEntry>)->Option<&'a BackupEntry>{
    for (index,_) in key.match_indices('/'){
        if let Some(entry)=current.get(&key[..index]){return Some(*entry);}
    }
    let prefix=format!("{key}/");
    current.range(prefix.clone()..).next()
        .filter(|(candidate,_)|candidate.starts_with(&prefix)).map(|(_,entry)|*entry)
}

/// Compare complete bounded hashes. Missing is only a candidate; real path
/// checks, a fresh comparison and user confirmation are required before copying.
pub fn plan_restore(backup:&BackupManifest,current:&BackupManifest,max_entries:usize,max_bytes:u64)
    ->Result<Vec<RestoreChange>,String>{
    backup.validate(max_entries,max_bytes)?;
    current.validate(max_entries,max_bytes)?;
    let b:BTreeMap<String,&BackupEntry>=backup.entries.iter().map(|e|(e.relative.to_lowercase(),e)).collect();
    let c:BTreeMap<String,&BackupEntry>=current.entries.iter().map(|e|(e.relative.to_lowercase(),e)).collect();
    let mut result=Vec::new();
    for (key,old) in &b{
        let (disposition,now)=match c.get(key){
            Some(now) if *old==*now=>(RestoreDisposition::Unchanged,Some((*now).clone())),
            Some(now)=>(RestoreDisposition::Conflict,Some((*now).clone())),
            None=>match prefix_conflict(key,&c){
                Some(now)=>(RestoreDisposition::Conflict,Some(now.clone())),
                None=>(RestoreDisposition::MissingCandidate,None),
            },
        };
        result.push(RestoreChange{relative:old.relative.clone(),disposition,backup:Some((*old).clone()),current:now});
    }
    for (key,now) in &c{
        if !b.contains_key(key){
            result.push(RestoreChange{relative:now.relative.clone(),disposition:RestoreDisposition::ExtraProtected,backup:None,current:Some((*now).clone())});
        }
    }
    result.sort_by_cached_key(|r|r.relative.to_lowercase());
    Ok(result)
}

#[cfg(test)]
mod tests{
    use super::*;
    fn entry(path:&str,hash:char)->BackupEntry{BackupEntry{relative:path.into(),bytes:1,sha256:hash.to_string().repeat(64)}}
    fn m(entries:Vec<BackupEntry>)->BackupManifest{
        BackupManifest::new("fixture".into(),1,"display only".into(),entries,20,1024).unwrap()
    }
    #[test]fn separates_unchanged_missing_conflict_and_protected_extra(){
        let b=m(vec![entry("same",'a'),entry("lost",'a'),entry("different",'a'),entry("Case",'a')]);
        let c=m(vec![entry("same",'a'),entry("different",'b'),entry("case",'a'),entry("extra",'c')]);
        let rows=plan_restore(&b,&c,20,1024).unwrap();
        let status=|p:&str|rows.iter().find(|e|e.relative==p).unwrap().disposition.clone();
        assert_eq!(status("same"),RestoreDisposition::Unchanged);
        assert_eq!(status("lost"),RestoreDisposition::MissingCandidate);
        assert_eq!(status("different"),RestoreDisposition::Conflict);
        assert_eq!(status("Case"),RestoreDisposition::Conflict);
        assert_eq!(status("extra"),RestoreDisposition::ExtraProtected);
    }
    #[test]fn both_file_directory_prefix_directions_are_conflicts(){
        let b=m(vec![entry("a/file",'a'),entry("b",'a')]);
        let c=m(vec![entry("A",'a'),entry("B/sub/file",'a')]);
        let rows=plan_restore(&b,&c,20,1024).unwrap();
        assert_eq!(rows.iter().filter(|r|r.disposition==RestoreDisposition::Conflict).count(),2);
        assert_eq!(rows.iter().filter(|r|r.disposition==RestoreDisposition::ExtraProtected).count(),2);
        assert!(!rows.iter().any(|r|r.disposition==RestoreDisposition::MissingCandidate));
    }
    #[test]fn malformed_input_rejected(){
        let mut b=m(vec![entry("a",'a')]);b.entries[0].relative="../escape".into();
        assert!(plan_restore(&b,&m(vec![]),20,1024).is_err());
        assert!(plan_restore(&m(vec![entry("a",'a')]),&m(vec![]),20,0).is_err());
    }
}
