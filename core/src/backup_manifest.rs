//! Content-backup metadata only. A manifest is evidence, not authority to read,
//! overwrite, delete or restore a path; trusted roots must be revalidated.
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const MAX_BACKUP_ENTRIES: usize = 20_000;
pub const MAX_BACKUP_BYTES: u64 = 4 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupEntry {
    pub relative: String,
    pub bytes: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupManifest {
    pub capture_id: String,
    pub captured_unix: i64,
    pub root_display: String,
    pub entries: Vec<BackupEntry>,
}

/// Portable, Windows-safe slash-separated names. Actual filesystem aliases and
/// races still need create-new and no-follow checks at the execution boundary.
pub fn validate_backup_relative(path: &str) -> Result<(), String> {
    if path.is_empty() || path.encode_utf16().count() > 1024 {
        return Err("invalid relative backup path length".into());
    }
    for part in path.split('/') {
        if part.is_empty() || part == "." || part == ".." ||
            part.encode_utf16().count() > 255 || part.ends_with(['.', ' ']) ||
            part.chars().any(|c| c.is_control() || matches!(c,'\\'|':'|'<'|'>'|'"'|'|'|'?'|'*')) {
            return Err("unsafe backup path component".into());
        }
        let stem = part.split('.').next().unwrap_or("").trim_end_matches(' ').to_ascii_uppercase();
        let reserved = matches!(stem.as_str(), "CON"|"PRN"|"AUX"|"NUL"|"CONIN$"|"CONOUT$") ||
            ["COM","LPT"].iter().any(|prefix| stem.strip_prefix(prefix)
                .is_some_and(|suffix| matches!(suffix,"1"|"2"|"3"|"4"|"5"|"6"|"7"|"8"|"9"|"¹"|"²"|"³")));
        if reserved { return Err("reserved Windows device name".into()); }
    }
    Ok(())
}

pub fn validate_capture_id(id: &str) -> Result<(), String> {
    if id.len()>128 || !id.as_bytes().first().is_some_and(u8::is_ascii_alphanumeric) ||
        !id.bytes().all(|b|b.is_ascii_alphanumeric() || matches!(b,b'-'|b'_'|b'.')) ||
        validate_backup_relative(id).is_err() {
        return Err("invalid backup capture id".into());
    }
    Ok(())
}

pub fn validate_backup_limits(max_entries: usize, max_bytes: u64) -> Result<(), String> {
    if !(1..=MAX_BACKUP_ENTRIES).contains(&max_entries) || !(1..=MAX_BACKUP_BYTES).contains(&max_bytes) {
        return Err("backup limits outside hard caps".into());
    }
    Ok(())
}

impl BackupManifest {
    pub fn validate(&self, max_entries: usize, max_bytes: u64) -> Result<u64,String> {
        validate_backup_limits(max_entries,max_bytes)?;
        validate_capture_id(&self.capture_id)?;
        if self.captured_unix < 0 || self.root_display.is_empty() ||
            self.root_display.encode_utf16().count()>4096 || self.root_display.chars().any(char::is_control) {
            return Err("invalid backup metadata".into());
        }
        if self.entries.len()>max_entries {return Err("backup entry cap exceeded".into());}
        let mut total=0u64;
        let mut paths=BTreeSet::new();
        for entry in &self.entries {
            validate_backup_relative(&entry.relative)?;
            if entry.sha256.len()!=64 || !entry.sha256.bytes().all(|b|b.is_ascii_digit() || (b'a'..=b'f').contains(&b)){
                return Err("invalid SHA-256 digest".into());
            }
            total=total.checked_add(entry.bytes).ok_or("backup size overflow")?;
            if total>max_bytes{return Err("backup byte cap exceeded".into());}
            if !paths.insert(entry.relative.to_lowercase()){return Err("duplicate or case-colliding backup path".into());}
        }
        for p in &paths {
            for (offset,_) in p.match_indices('/') {
                if paths.contains(&p[..offset]){return Err("file/directory backup conflict".into());}
            }
        }
        Ok(total)
    }

    pub fn new(capture_id:String,captured_unix:i64,root_display:String,entries:Vec<BackupEntry>,
               max_entries:usize,max_bytes:u64) -> Result<Self,String> {
        // Validate before sorting to cap untrusted input and avoid repeated allocations.
        let mut manifest=Self{capture_id,captured_unix,root_display,entries};
        manifest.validate(max_entries,max_bytes)?;
        manifest.entries.sort_by_cached_key(|entry|entry.relative.to_lowercase());
        Ok(manifest)
    }
}

#[cfg(test)]
mod tests{
    use super::*;
    fn entry(relative:&str,bytes:u64)->BackupEntry{BackupEntry{relative:relative.into(),bytes,sha256:"a".repeat(64)}}
    fn build(entries:Vec<BackupEntry>)->Result<BackupManifest,String>{
        BackupManifest::new("capture-1".into(),1,"fixture".into(),entries,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)
    }
    #[test] fn validates_and_sorts(){
        let m=build(vec![entry("z/空.txt",1),entry("A.txt",2)]).unwrap();
        assert_eq!(m.entries[0].relative,"A.txt");assert_eq!(m.validate(2,3).unwrap(),3);
    }
    #[test] fn rejects_path_traversal_and_windows_aliases(){
        for p in ["","/a","a/../b","a/./b","a//b","a\\b","C:abc","a:stream","CON.txt","prn","AUX.foo","COM¹.txt","lpt9","a.","a ","a?b","a\u{0000}b","a/CONOUT$"] {
            assert!(build(vec![entry(p,1)]).is_err(),"{p:?}");
        }
        assert!(build(vec![entry(&"a".repeat(256),1)]).is_err());
    }
    #[test] fn rejects_conflicts_and_caps(){
        assert!(build(vec![entry("A",1),entry("a",1)]).is_err());
        assert!(build(vec![entry("a",1),entry("A/child",1)]).is_err());
        assert!(build(vec![entry("x",MAX_BACKUP_BYTES),entry("y",1)]).is_err());
        assert!(build(vec![entry("x",u64::MAX)]).is_err());
        let mut bad=entry("x",1);bad.sha256="A".repeat(64);assert!(build(vec![bad]).is_err());
        assert!(build(vec![entry("x",2)]).unwrap().validate(1,1).is_err());
        assert!(validate_backup_limits(0,1).is_err());
        for id in ["", "CON", "a.", "../a", "a/b"] {assert!(validate_capture_id(id).is_err());}
    }
}
