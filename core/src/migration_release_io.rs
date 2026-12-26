//! Handle-based removal of an explicitly archived old migration copy.
//! Never recursively deletes or follows reparse points. A verified archive file
//! handle stays open against writes/deletion until the old file is removed.
//! https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-setfileinformationbyhandle
//! https://learn.microsoft.com/en-us/windows/win32/api/winbase/ns-winbase-file_stream_info
#![cfg(windows)]
use crate::{
    backup_io::{checked_file_path,hash_reader,open_read,verify_handle_path},
    backup_manifest::{BackupEntry,validate_backup_relative},junction::ntfs_directory,
    migration_metadata::ensure_plain_metadata,migration_security::{handle_security_description,security_description},
    migration_tree::MigrationEvidence,restore_move::ensure_single_link,
};
use std::{ffi::c_void,fs::{self,File,OpenOptions},io::ErrorKind,os::windows::{fs::{MetadataExt,OpenOptionsExt},io::AsRawHandle},path::Path};
#[link(name="kernel32")]
extern "system"{
    fn GetFileInformationByHandleEx(handle:*mut c_void,class:u32,info:*mut c_void,size:u32)->i32;
    fn SetFileInformationByHandle(handle:*mut c_void,class:u32,info:*mut c_void,size:u32)->i32;
}
fn ensure_streams(file:&File,directory:bool)->Result<(),String>{
    // DWORD offsets and 64-bit lengths require at least 8-byte alignment.
    let mut buffer=vec![0u64;8192];
    let len=buffer.len()*8;
    let ok=unsafe{GetFileInformationByHandleEx(file.as_raw_handle(),7,buffer.as_mut_ptr().cast(),len as u32)};
    if ok==0{
        let error=std::io::Error::last_os_error();
        return if directory&&error.raw_os_error()==Some(38){Ok(())}else{Err(error.to_string())};
    }
    if directory{return Err("directory contains an unexpected NTFS data stream".into());}
    let bytes=unsafe{std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(),len)};
    let next=u32::from_le_bytes(bytes[0..4].try_into().map_err(|_|"invalid stream header")?);
    let name_len=u32::from_le_bytes(bytes[4..8].try_into().map_err(|_|"invalid stream header")?) as usize;
    if next!=0||name_len==0||name_len%2!=0||name_len>len-24{return Err("unexpected alternate data stream".into());}
    let name:Vec<u16>=bytes[24..24+name_len].chunks_exact(2).map(|b|u16::from_le_bytes([b[0],b[1]])).collect();
    if String::from_utf16(&name).map_err(|e|e.to_string())?!="::$DATA"{return Err("unexpected NTFS stream name".into());}
    Ok(())
}
fn open_for_delete(path:&Path,directory:bool)->Result<File,String>{
    let file=OpenOptions::new().access_mode(0x80010000).share_mode(0)
        .custom_flags(0x00200000|if directory{0x02000000}else{0}).open(path).map_err(|e|e.to_string())?;
    verify_handle_path(&file,path)?;
    let meta=file.metadata().map_err(|e|e.to_string())?;
    if meta.file_attributes()&0x400!=0||meta.is_dir()!=directory||meta.is_file()==directory{
        return Err("old migration object is not an expected ordinary file/directory".into());
    }
    ensure_streams(&file,directory)?;
    Ok(file)
}
fn verify_file(file:&mut File,path:&Path,entry:&BackupEntry,e:&MigrationEvidence)->Result<(),String>{
    verify_handle_path(file,path)?;ensure_single_link(file)?;ensure_streams(file,false)?;
    let metadata=file.metadata().map_err(|err|err.to_string())?;
    let attrs=*e.attributes.get(&entry.relative).ok_or("missing old-file attribute evidence")?;
    let modified=*e.modified.get(&entry.relative).ok_or("missing old-file modification time evidence")?;
    let security=e.security.get(&entry.relative).ok_or("missing old-file permissions evidence")?;
    if metadata.len()!=entry.bytes||metadata.file_attributes()!=attrs||metadata.modified().ok()!=Some(modified)||
        handle_security_description(file)?!=*security{return Err("old or archived file metadata differs".into());}
    let (bytes,sha)=hash_reader(file,entry.bytes)?;
    if bytes!=entry.bytes||sha!=entry.sha256{return Err("old or archived file content differs".into());}
    Ok(())
}
fn remove_handle(file:File,path:&Path)->Result<(),String>{
    verify_handle_path(&file,path)?;
    // FILE_DISPOSITION_INFO contains one BOOLEAN. Mark only this opened object,
    // then close it; never call recursive or path-based delete.
    let mut delete=1u8;
    if unsafe{SetFileInformationByHandle(file.as_raw_handle(),4,(&mut delete as *mut u8).cast(),1)}==0{
        return Err(std::io::Error::last_os_error().to_string());
    }
    drop(file);
    match fs::symlink_metadata(path){
        Err(e) if e.kind()==ErrorKind::NotFound=>Ok(()),
        Ok(_)=>Err(format!("old path still exists after deletion: {}",path.display())),
        Err(e)=>Err(e.to_string()),
    }
}
pub(crate) fn release_file(old:&Path,archive:&Path,entry:&BackupEntry,e:&MigrationEvidence)->Result<(),String>{
    let old=checked_file_path(old,&entry.relative)?;
    let archive=checked_file_path(archive,&entry.relative)?;
    ensure_plain_metadata(&old)?;ensure_plain_metadata(&archive)?;
    let mut preserved=open_read(&archive)?;
    verify_file(&mut preserved,&archive,entry,e)?;
    let mut original=open_for_delete(&old,false)?;
    verify_file(&mut original,&old,entry,e)?;
    remove_handle(original,&old)?;
    drop(preserved);
    Ok(())
}
pub(crate) fn release_empty_directory(old:&Path,archive:&Path,name:&str,e:&MigrationEvidence)->Result<(),String>{
    validate_backup_relative(name)?;
    let path=ntfs_directory(&old.join(name))?;
    let archived=ntfs_directory(&archive.join(name))?;
    let expected=e.security.get(name).ok_or("missing directory permission evidence")?;
    if security_description(&archived)?!=*expected{return Err("archived directory permissions differ".into());}
    ensure_plain_metadata(&path)?;
    if fs::read_dir(&path).map_err(|err|err.to_string())?.next().transpose().map_err(|err|err.to_string())?.is_some(){
        return Err("old directory isn't empty; no unknown files removed".into());
    }
    let file=open_for_delete(&path,true)?;
    if handle_security_description(&file)?!=*expected||
        file.metadata().map_err(|err|err.to_string())?.file_attributes()!=*e.attributes.get(name).ok_or("missing directory attributes")?{
        return Err("old directory security or attributes changed".into());
    }
    remove_handle(file,&path)
}