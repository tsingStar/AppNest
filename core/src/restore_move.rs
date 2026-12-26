//! Windows no-replace staged-file move. No copy-across-volume, replacement,
//! or delayed reboot flags. Parent checks do not eliminate TOCTOU races.
use std::{fs::File,path::Path};

/// Reject a source handle that has more than one hard link. Moving one name of
/// a multiply-linked file would leave the other names pointing at the same data.
/// Any failure to query the handle fails closed. Microsoft docs:
/// https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-getfileinformationbyhandle
#[cfg(windows)]
pub(crate) fn ensure_single_link(file:&File)->Result<(),String>{
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    struct FileTime{dw_low_date_time:u32,dw_high_date_time:u32}
    // Field order/size mirrors the Windows BY_HANDLE_FILE_INFORMATION layout.
    #[repr(C)]
    #[allow(dead_code)]
    struct ByHandleFileInformation{
        dw_file_attributes:u32,
        ft_creation_time:FileTime,
        ft_last_access_time:FileTime,
        ft_last_write_time:FileTime,
        dw_volume_serial_number:u32,
        n_file_size_high:u32,
        n_file_size_low:u32,
        n_number_of_links:u32,
        n_file_index_high:u32,
        n_file_index_low:u32,
    }
    #[link(name="kernel32")]
    extern "system"{fn GetFileInformationByHandle(file:*mut std::ffi::c_void,info:*mut ByHandleFileInformation)->i32;}
    // SAFETY: the struct is plain data and the handle is valid for the File's lifetime.
    let mut info:ByHandleFileInformation=unsafe{std::mem::zeroed()};
    // SAFETY: valid open read handle, non-null writable out-parameter.
    if unsafe{GetFileInformationByHandle(file.as_raw_handle(),&mut info)}==0{
        return Err(std::io::Error::last_os_error().to_string());
    }
    if info.n_number_of_links!=1{
        return Err("restore source has multiple hard links".into());
    }
    Ok(())
}
#[cfg(not(windows))]
pub(crate) fn ensure_single_link(_file:&File)->Result<(),String>{
    Err("single-link verification supported only on Windows".into())
}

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
    ensure_single_link(&handle)?;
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
    #[test] fn hard_linked_source_rejected(){
        let temp=tempfile::tempdir().unwrap();
        let root=fs::canonicalize(temp.path()).unwrap();
        let first=root.join("first");let second=root.join("second");
        fs::write(&first,b"shared").unwrap();
        // Skip when the filesystem cannot create hard links.
        if fs::hard_link(&first,&second).is_err(){return;}
        let target=root.join("target");
        assert!(move_staged_no_replace(&second,&target).is_err());
        assert!(move_staged_no_replace(&first,&target).is_err());
        assert!(!target.exists());
        assert_eq!(fs::read(&first).unwrap(),b"shared");
        assert_eq!(fs::read(&second).unwrap(),b"shared");
    }
}
