//! Explicit optional app data directory override. No migration of existing
//! local data. Never adopt an unrelated populated directory or overwrite files.
#![cfg(windows)]
use crate::{backup_io::open_read,migration_tree::validate_migration_source};
use std::{fs::{self,OpenOptions},io::{Read,Write,ErrorKind},path::{Path,PathBuf}};
const MARKER:&[u8]=b"AppNest local data root v1\n";
pub fn prepare_data_root(path:&Path)->Result<PathBuf,String>{
    let root=validate_migration_source(path)?;
    let marker=root.join("appnest-data-root.marker");
    match fs::symlink_metadata(&marker){
        Ok(_)=>{
            let mut bytes=Vec::new();
            open_read(&marker)?.take((MARKER.len()+1) as u64).read_to_end(&mut bytes).map_err(|e|e.to_string())?;
            if bytes!=MARKER{return Err("existing AppNest data-root marker is invalid".into());}
        }
        Err(e) if e.kind()==ErrorKind::NotFound=>{
            if fs::read_dir(&root).map_err(|e|e.to_string())?.next().transpose().map_err(|e|e.to_string())?.is_some(){
                return Err("choose an empty dedicated AppNest data folder".into());
            }
            let mut file=OpenOptions::new().write(true).create_new(true).open(&marker).map_err(|e|e.to_string())?;
            file.write_all(MARKER).map_err(|e|e.to_string())?;
            file.sync_all().map_err(|e|e.to_string())?;
        }
        Err(e)=>return Err(e.to_string()),
    }
    Ok(root)
}
#[cfg(test)]
mod tests{
    use super::*;
    #[test]
    fn only_empty_or_explicitly_initialized_fixture_data_root_is_adopted(){
        let t=tempfile::tempdir().unwrap();
        let empty=t.path().join("empty");let occupied=t.path().join("occupied");
        fs::create_dir(&empty).unwrap();fs::create_dir(&occupied).unwrap();
        fs::write(occupied.join("keep"),b"keep").unwrap();
        assert!(prepare_data_root(&occupied).is_err());
        assert_eq!(fs::read(occupied.join("keep")).unwrap(),b"keep");
        assert!(!occupied.join("appnest-data-root.marker").exists());
        let path=prepare_data_root(&empty).unwrap();
        assert_eq!(fs::read(path.join("appnest-data-root.marker")).unwrap(),MARKER);
        assert_eq!(prepare_data_root(&empty).unwrap(),path);
    }
}