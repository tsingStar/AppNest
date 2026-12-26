//! NTFS junction creation and raw mount-point verification. Never follows,
//! replaces or deletes the link itself. Explicit trusted paths are required.
//! Microsoft: https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/ns-ntifs-_reparse_data_buffer
//! https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_set_reparse_point
#![cfg(windows)]
use crate::{backup_io::disjoint_roots,backup_manifest::validate_backup_relative,monitor::validate_scan_root,migration_security::{secure_new_directory,handle_security_description}};
use std::{ffi::c_void,fs::{self,File,OpenOptions},os::windows::{fs::{MetadataExt,OpenOptionsExt},io::AsRawHandle},path::{Path,PathBuf}};

const MOUNT_POINT:u32=0xA0000003;
const SET_REPARSE:u32=0x000900A4;
const GET_REPARSE:u32=0x000900A8;
const MAX_BUFFER:usize=16*1024;
const REPARSE_FLAG:u32=0x00200000;
const BACKUP_FLAG:u32=0x02000000;
#[link(name="kernel32")]
extern "system"{
    fn DeviceIoControl(handle:*mut c_void,control:u32,input:*mut c_void,input_len:u32,
        output:*mut c_void,output_len:u32,returned:*mut u32,overlapped:*mut c_void)->i32;
    fn GetVolumeInformationW(root:*const u16,name:*mut u16,name_size:u32,serial:*mut u32,max_component:*mut u32,
        flags:*mut u32,fs_name:*mut u16,fs_size:u32)->i32;
}
fn dos_path(path:&Path)->Result<String,String>{
    let raw=path.to_str().ok_or("non-Unicode junction target")?;
    let name=raw.strip_prefix(r"\\?\").unwrap_or(raw);
    let bytes=name.as_bytes();
    if bytes.len()<4||!bytes[0].is_ascii_alphabetic()||bytes[1]!=b':'||bytes[2]!=b'\\'||name.contains('\0'){
        return Err("junction requires a local disk path".into());
    }
    Ok(name.to_owned())
}
pub(crate) fn ntfs_directory(path:&Path)->Result<PathBuf,String>{
    let canonical=validate_scan_root(path)?;
    let dos=dos_path(&canonical)?;
    let root:Vec<u16>=dos[..3].encode_utf16().chain(Some(0)).collect();
    let mut name=[0u16;32];
    // Only the filesystem name is requested for the checked existing local drive.
    let ok=unsafe{GetVolumeInformationW(root.as_ptr(),std::ptr::null_mut(),0,std::ptr::null_mut(),std::ptr::null_mut(),
        std::ptr::null_mut(),name.as_mut_ptr(),name.len() as u32)};
    if ok==0{return Err(std::io::Error::last_os_error().to_string());}
    let end=name.iter().position(|c|*c==0).ok_or("unterminated filesystem name")?;
    if String::from_utf16(&name[..end]).map_err(|e|e.to_string())?!="NTFS"{return Err("junction requires NTFS local volumes".into());}
    Ok(canonical)
}
pub(crate) fn ntfs_volume_serial(path:&Path)->Result<u32,String>{
    let canonical=ntfs_directory(path)?;let dos=dos_path(&canonical)?;
    let root:Vec<u16>=dos[..3].encode_utf16().chain(Some(0)).collect();
    let mut serial=0u32;
    let ok=unsafe{GetVolumeInformationW(root.as_ptr(),std::ptr::null_mut(),0,&mut serial,std::ptr::null_mut(),std::ptr::null_mut(),std::ptr::null_mut(),0)};
    if ok==0{return Err(std::io::Error::last_os_error().to_string());}
    Ok(serial)
}
fn checked_paths(link:&Path,target:&Path)->Result<(PathBuf,PathBuf),String>{
    if !link.is_absolute(){return Err("junction path must be absolute".into());}
    let parent=ntfs_directory(link.parent().ok_or("missing junction parent")?)?;
    let name=link.file_name().and_then(|s|s.to_str()).ok_or("invalid junction name")?;
    validate_backup_relative(name)?;
    let link=parent.join(name);
    let target=ntfs_directory(target)?;
    disjoint_roots(&link,&target)?;
    Ok((link,target))
}
fn encode_target(target:&Path)->Result<Vec<u8>,String>{
    let print=dos_path(target)?;
    let substitute=format!(r"\??\{}",print);
    let subst:Vec<u16>=substitute.encode_utf16().collect();
    let printed:Vec<u16>=print.encode_utf16().collect();
    let sub_len=subst.len().checked_mul(2).ok_or("substitute length overflow")?;
    let print_len=printed.len().checked_mul(2).ok_or("print length overflow")?;
    let print_offset=sub_len+2;
    let data_len=8+sub_len+2+print_len+2;
    if data_len+8>MAX_BUFFER{return Err("junction target exceeds reparse buffer".into());}
    let mut buf=Vec::with_capacity(8+data_len);
    buf.extend_from_slice(&MOUNT_POINT.to_le_bytes());
    for value in [data_len,0,0,sub_len,print_offset,print_len]{
        buf.extend_from_slice(&u16::try_from(value).map_err(|_|"junction buffer offset overflow")?.to_le_bytes());
    }
    for unit in subst.into_iter().chain(Some(0)).chain(printed).chain(Some(0)){buf.extend_from_slice(&unit.to_le_bytes());}
    Ok(buf)
}
fn open_link(path:&Path,write:bool)->Result<File,String>{
    OpenOptions::new().access_mode(if write{0xC0000000}else{0x80000000})
        .share_mode(0).custom_flags(REPARSE_FLAG|BACKUP_FLAG).open(path).map_err(|e|e.to_string())
}
fn get_raw(file:&File)->Result<Vec<u8>,String>{
    let mut buf=vec![0u8;MAX_BUFFER];let mut returned=0u32;
    let success=unsafe{DeviceIoControl(file.as_raw_handle(),GET_REPARSE,std::ptr::null_mut(),0,buf.as_mut_ptr().cast(),
        buf.len() as u32,&mut returned,std::ptr::null_mut())};
    if success==0{return Err(std::io::Error::last_os_error().to_string());}
    if returned as usize>buf.len()||returned<16{return Err("invalid reparse data size".into());}
    buf.truncate(returned as usize);Ok(buf)
}
fn verify_handle(file:&File,target:&Path)->Result<(),String>{
    let raw=get_raw(file)?;
    let expected=encode_target(target)?;
    // Our mount-point encoding is deterministic; compare exact tag, length,
    // offsets and UTF16 paths, ignoring the reserved two-byte header field.
    if raw.len()!=expected.len()||raw[..6]!=expected[..6]||raw[8..]!=expected[8..]{
        return Err("junction target or reparse tag does not match".into());
    }
    Ok(())
}
pub(crate) fn verify_junction(link:&Path,target:&Path)->Result<(),String>{
    let (link,target)=checked_paths(link,target)?;
    let attrs=fs::symlink_metadata(&link).map_err(|e|e.to_string())?.file_attributes();
    if attrs&0x400==0||attrs&0x10==0{return Err("expected directory junction".into());}
    let file=open_link(&link,false)?;
    verify_handle(&file,&target)
}
#[cfg(test)]
pub(crate) fn create_junction(link:&Path,target:&Path)->Result<(),String>{
    let (link,target)=checked_paths(link,target)?;
    // Create only a previously absent directory. A failure retains it for audit;
    // never remove an existing directory or attempt to repair an unknown link.
    fs::create_dir(&link).map_err(|e|e.to_string())?;
    configure_junction(&link,&target,None)
}
pub(crate) fn create_secure_junction(source:&Path,link:&Path,target:&Path,expected:&str)->Result<(),String>{
    let (link,target)=checked_paths(link,target)?;
    secure_new_directory(source,&link,expected)?;
    configure_junction(&link,&target,Some(expected))
}
pub(crate) fn verify_secure_junction(link:&Path,target:&Path,expected:&str)->Result<(),String>{
    let (link,target)=checked_paths(link,target)?;
    let file=open_link(&link,false)?;verify_handle(&file,&target)?;
    if handle_security_description(&file)?!=expected{return Err("junction security descriptor mismatch".into());}
    Ok(())
}
fn configure_junction(link:&Path,target:&Path,expected:Option<&str>)->Result<(),String>{
    let mut data=encode_target(target)?;
    let file=open_link(link,true)?;
    let attrs=file.metadata().map_err(|e|e.to_string())?.file_attributes();
    if attrs&0x400!=0||attrs&0x10==0{return Err("new junction placeholder changed".into());}
    if let Some(expected)=expected{if handle_security_description(&file)?!=expected{return Err("junction placeholder permissions changed".into());}}
    let mut returned=0u32;
    let success=unsafe{DeviceIoControl(file.as_raw_handle(),SET_REPARSE,data.as_mut_ptr().cast(),data.len() as u32,
        std::ptr::null_mut(),0,&mut returned,std::ptr::null_mut())};
    if success==0{return Err(format!("set junction failed: {}; inspect {}",std::io::Error::last_os_error(),link.display()));}
    verify_handle(&file,target)?;
    if let Some(expected)=expected{if handle_security_description(&file)?!=expected{return Err("junction permissions changed".into());}}
    drop(file);
    if let Some(expected)=expected{verify_secure_junction(link,target,expected)}else{verify_junction(link,target)}
}