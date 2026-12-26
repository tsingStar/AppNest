//! Read-only NTFS metadata preflight. Rejects features this migration path
//! would not preserve. Does not follow intentional reparse points or write.
//! https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-findfirststreamw
#![cfg(windows)]
use crate::{backup_io::open_read,restore_move::ensure_single_link};
use std::{ffi::c_void,fs,os::windows::{ffi::OsStrExt,fs::MetadataExt},path::Path};

#[repr(C)]
struct StreamData{size:i64,name:[u16;296]}
#[link(name="kernel32")]
extern "system"{
    fn FindFirstStreamW(path:*const u16,level:u32,data:*mut StreamData,flags:u32)->*mut c_void;
    fn FindNextStreamW(handle:*mut c_void,data:*mut StreamData)->i32;
    fn FindClose(handle:*mut c_void)->i32;
}
struct Search(*mut c_void);
impl Drop for Search{
    fn drop(&mut self){unsafe{FindClose(self.0);}}
}
fn no_named_streams(path:&Path,directory:bool)->Result<(),String>{
    let mut wide:Vec<u16>=path.as_os_str().encode_wide().collect();
    if wide.contains(&0){return Err("invalid stream path".into());}
    wide.push(0);
    let mut data=StreamData{size:0,name:[0;296]};
    let handle=unsafe{FindFirstStreamW(wide.as_ptr(),0,&mut data,0)};
    if handle as isize == -1{
        let error=std::io::Error::last_os_error();
        return if directory&&error.raw_os_error()==Some(38){Ok(())}else{Err(error.to_string())};
    }
    let handle=Search(handle);
    let end=data.name.iter().position(|x|*x==0).ok_or("invalid stream name")?;
    let stream=String::from_utf16(&data.name[..end]).map_err(|e|e.to_string())?;
    if directory||stream!="::$DATA"{return Err(format!("named alternate data stream is not supported: {}",path.display()));}
    // A regular file must have just the unnamed default stream.
    if unsafe{FindNextStreamW(handle.0,&mut data)}!=0{
        return Err(format!("multiple data streams are not supported: {}",path.display()));
    }
    let error=std::io::Error::last_os_error();
    if error.raw_os_error()!=Some(38){return Err(error.to_string());}
    Ok(())
}
pub(crate) fn ensure_plain_metadata(path:&Path)->Result<(),String>{
    let metadata=fs::symlink_metadata(path).map_err(|e|e.to_string())?;
    let attrs=metadata.file_attributes();
    // Preserve only the ordinary unnamed-file content and directory shape in
    // this version. Reject even hidden, read-only or compressed resources.
    let allowed=0x10|0x20|0x80|0x2000; // directory, archive, normal, not content indexed
    if attrs&!allowed!=0||(!metadata.is_dir()&&!metadata.is_file())||metadata.file_type().is_symlink(){
        return Err(format!("special file metadata ({attrs:#x}) is not supported in migration: {}",path.display()));
    }
    if metadata.is_file(){
        let file=open_read(path)?;ensure_single_link(&file)?;
        no_named_streams(path,false)?;
    }else{no_named_streams(path,true)?;}
    let after=fs::symlink_metadata(path).map_err(|e|e.to_string())?;
    if after.file_attributes()!=attrs||after.is_dir()!=metadata.is_dir()||after.is_file()!=metadata.is_file(){
        return Err("migration metadata changed during validation".into());
    }
    Ok(())
}