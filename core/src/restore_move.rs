//! Windows no-replace staged-file move. No copy-across-volume, replacement,
//! or delayed reboot flags. Parent checks do not eliminate TOCTOU races.
use std::path::Path;

#[cfg(windows)]
pub(crate) fn move_staged_no_replace(source:&Path,target:&Path)->Result<(),String>{
    use crate::{backup_capture::checked_dir,backup_io::open_read,backup_manifest::validate_backup_relative};
    use std::{fs,io::ErrorKind,os::windows::ffi::OsStrExt};
    #[link(name="kernel32")]
    extern "system"{fn MoveFileExW(from:*const u16,to:*const u16,flags:u32)->i32;}
    if !source.is_absolute()||!target.is_absolute(){return Err("restore move requires absolute paths".into());}
    let parent_source=source.parent().ok_or("missing staged parent")?;
    let parent_target=target.parent().ok_or("missing destination parent")?;
    for p in [source,target]{
        validate_backup_relative(p.file_name().and_then(|n|n.to_str()).ok_or("invalid filename")?)?;
    }
    checked_dir(parent_source)?;checked_dir(parent_target)?;
    let handle=open_read(source)?;
    match fs::symlink_metadata(target){
        Err(e) if e.kind()==ErrorKind::NotFound=>{},
        Ok(_)=>return Err("restore destination already exists".into()),
        Err(e)=>return Err(e.to_string()),
    }
    let wide=|p:&Path|->Result<Vec<u16>,String>{
        let mut chars:Vec<u16>=p.as_os_str().encode_wide().collect();
        if chars.contains(&0){return Err("invalid path".into());}
        chars.push(0);Ok(chars)
    };
    let from=wide(source)?;let to=wide(target)?;
    checked_dir(parent_source)?;checked_dir(parent_target)?;
    drop(handle); // sharing denies rename until held read handle is closed.
    // SAFETY: both paths are NUL terminated. No MOVEFILE_REPLACE_EXISTING or
    // MOVEFILE_COPY_ALLOWED. Docs: https://learn.microsoft.com/windows/win32/api/winbase/nf-winbase-movefileexw
    if unsafe{MoveFileExW(from.as_ptr(),to.as_ptr(),8)}==0{
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(())
}
#[cfg(not(windows))]
pub(crate) fn move_staged_no_replace(_source:&Path,_target:&Path)->Result<(),String>{
    Err("missing-file restore supported only on Windows".into())
}

#[cfg(all(test,windows))]
mod tests{
    use super::*;
    use std::fs;
    #[test] fn no_replace_preserves_existing_file(){
        let temp=tempfile::tempdir().unwrap();
        let root=fs::canonicalize(temp.path()).unwrap();
        let from=root.join("stage");let to=root.join("target");
        fs::write(&from,b"staged").unwrap();fs::write(&to,b"keep").unwrap();
        assert!(move_staged_no_replace(&from,&to).is_err());
        assert_eq!(fs::read(&from).unwrap(),b"staged");assert_eq!(fs::read(&to).unwrap(),b"keep");
        let absent=root.join("absent");
        move_staged_no_replace(&from,&absent).unwrap();
        assert!(!from.exists());assert_eq!(fs::read(&absent).unwrap(),b"staged");
    }
}
