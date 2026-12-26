//! Secure creation of new migration objects with matching owner/group/DACL.
//! No existing object ACL is modified. A mismatch fails before copying payload.
//! https://learn.microsoft.com/en-us/windows/win32/api/aclapi/nf-aclapi-getsecurityinfo
//! https://learn.microsoft.com/en-us/windows/win32/fileio/file-security-and-access-rights
#![cfg(windows)]
use crate::{backup_io::verify_handle_path,backup_manifest::validate_backup_relative,junction::ntfs_directory};
use std::{ffi::c_void,fs::{File,OpenOptions},os::windows::{ffi::OsStrExt,fs::{MetadataExt,OpenOptionsExt},io::{AsRawHandle,FromRawHandle}},path::{Path,PathBuf}};

const SECURITY_INFO:u32=1|2|4; // owner, group, DACL; not SACL.
const OPEN_REPARSE:u32=0x00200000;
const BACKUP_SEMANTICS:u32=0x02000000;
#[repr(C)]
struct SecurityAttributes{length:u32,descriptor:*mut c_void,inherit:i32}
#[link(name="advapi32")]
extern "system"{
    fn GetSecurityInfo(handle:*mut c_void,object_type:u32,info:u32,owner:*mut *mut c_void,group:*mut *mut c_void,
        dacl:*mut *mut c_void,sacl:*mut *mut c_void,descriptor:*mut *mut c_void)->u32;
    fn GetSecurityDescriptorDacl(descriptor:*mut c_void,present:*mut i32,dacl:*mut *mut c_void,defaulted:*mut i32)->i32;
    fn ConvertSecurityDescriptorToStringSecurityDescriptorW(descriptor:*mut c_void,revision:u32,info:u32,
        text:*mut *mut u16,length:*mut u32)->i32;
}
#[link(name="kernel32")]
extern "system"{
    fn LocalFree(memory:*mut c_void)->*mut c_void;
    fn CreateDirectoryW(path:*const u16,attrs:*mut SecurityAttributes)->i32;
    fn CreateFileW(path:*const u16,access:u32,share:u32,attrs:*mut SecurityAttributes,creation:u32,flags:u32,
        template:*mut c_void)->*mut c_void;
}
struct LocalAllocation(*mut c_void);
impl Drop for LocalAllocation{fn drop(&mut self){if !self.0.is_null(){unsafe{LocalFree(self.0);}}}}
struct Descriptor{memory:LocalAllocation,sddl:String}
fn descriptor(file:&File)->Result<Descriptor,String>{
    let mut sd=std::ptr::null_mut();
    let status=unsafe{GetSecurityInfo(file.as_raw_handle(),1,SECURITY_INFO,std::ptr::null_mut(),std::ptr::null_mut(),
        std::ptr::null_mut(),std::ptr::null_mut(),&mut sd)};
    let memory=LocalAllocation(sd);
    if status!=0{return Err(std::io::Error::from_raw_os_error(status as i32).to_string());}
    if memory.0.is_null(){return Err("missing security descriptor".into());}
    let mut present=0;let mut defaulted=0;let mut dacl=std::ptr::null_mut();
    if unsafe{GetSecurityDescriptorDacl(memory.0,&mut present,&mut dacl,&mut defaulted)}==0{
        return Err(std::io::Error::last_os_error().to_string());
    }
    if present==0||dacl.is_null(){return Err("missing or unrestricted DACL is not supported".into());}
    let mut text=std::ptr::null_mut();let mut length=0u32;
    let ok=unsafe{ConvertSecurityDescriptorToStringSecurityDescriptorW(memory.0,1,SECURITY_INFO,&mut text,&mut length)};
    let text_memory=LocalAllocation(text.cast());
    if ok==0{return Err(std::io::Error::last_os_error().to_string());}
    if text_memory.0.is_null()||length==0||length>4096{return Err("security descriptor exceeds supported size".into());}
    let units=unsafe{std::slice::from_raw_parts(text,length as usize)};
    let end=units.iter().position(|&c|c==0).unwrap_or(units.len());
    let sddl=String::from_utf16(&units[..end]).map_err(|e|e.to_string())?;
    if sddl.is_empty(){return Err("empty security descriptor".into());}
    Ok(Descriptor{memory,sddl})
}
fn open_security(path:&Path)->Result<File,String>{
    let file=OpenOptions::new().access_mode(0x20000).share_mode(7)
        .custom_flags(OPEN_REPARSE|BACKUP_SEMANTICS).open(path).map_err(|e|e.to_string())?;
    if file.metadata().map_err(|e|e.to_string())?.file_attributes()&0x400!=0{
        return Err("security inspection refuses reparse points".into());
    }
    verify_handle_path(&file,path)?;
    Ok(file)
}
pub(crate) fn handle_security_description(file:&File)->Result<String,String>{descriptor(file).map(|d|d.sddl)}
pub(crate) fn security_description(path:&Path)->Result<String,String>{
    descriptor(&open_security(path)?).map(|d|d.sddl)
}
fn child(path:&Path)->Result<PathBuf,String>{
    if !path.is_absolute(){return Err("target must be absolute".into());}
    let parent=ntfs_directory(path.parent().ok_or("missing target parent")?)?;
    let name=path.file_name().and_then(|n|n.to_str()).ok_or("invalid target name")?;
    validate_backup_relative(name)?;
    Ok(parent.join(name))
}
fn wide(path:&Path)->Result<Vec<u16>,String>{
    let mut name:Vec<u16>=path.as_os_str().encode_wide().collect();
    if name.contains(&0){return Err("invalid target path".into());}
    name.push(0);Ok(name)
}
fn attrs(d:&Descriptor)->SecurityAttributes{
    SecurityAttributes{length:std::mem::size_of::<SecurityAttributes>() as u32,descriptor:d.memory.0,inherit:0}
}
pub(crate) fn secure_new_directory(source:&Path,target:&Path,expected:&str)->Result<PathBuf,String>{
    let source=ntfs_directory(source)?;
    let d=descriptor(&open_security(&source)?)?;
    if d.sddl!=expected{return Err("source directory permissions changed".into());}
    let target=child(target)?;
    let name=wide(&target)?;let mut sa=attrs(&d);
    if unsafe{CreateDirectoryW(name.as_ptr(),&mut sa)}==0{return Err(std::io::Error::last_os_error().to_string());}
    let verified=ntfs_directory(&target)?;
    if security_description(&verified)?!=d.sddl{
        return Err(format!("target directory owner/group/DACL differs; no payload copied: {}",verified.display()));
    }
    Ok(verified)
}
pub(crate) fn secure_new_file(source:&File,target:&Path,expected:&str)->Result<File,String>{
    let d=descriptor(source)?;
    if d.sddl!=expected{return Err("source file permissions changed".into());}
    let target=child(target)?;
    let name=wide(&target)?;let mut sa=attrs(&d);
    let handle=unsafe{CreateFileW(name.as_ptr(),0xC0000000,1,&mut sa,1,OPEN_REPARSE|0x80,std::ptr::null_mut())};
    if handle as isize == -1{return Err(std::io::Error::last_os_error().to_string());}
    let file=unsafe{File::from_raw_handle(handle)};
    verify_handle_path(&file,&target)?;
    if descriptor(&file)?.sddl!=d.sddl{
        return Err(format!("target file owner/group/DACL differs; no payload copied: {}",target.display()));
    }
    Ok(file)
}

#[cfg(test)]
mod tests{
    use super::*;
    use std::{fs,io::Write};
    use crate::backup_io::open_read;
    #[test]
    fn new_objects_require_matching_security_and_never_replace(){
        let temp=tempfile::tempdir().unwrap();
        let root=ntfs_directory(temp.path()).unwrap();
        let source=root.join("source");let target=root.join("target");
        fs::create_dir(&source).unwrap();
        let expected=security_description(&source).unwrap();
        assert!(secure_new_directory(&source,&target,"wrong").is_err());
        assert!(!target.exists());
        let target=secure_new_directory(&source,&target,&expected).unwrap();
        assert_eq!(security_description(&source).unwrap(),security_description(&target).unwrap());
        let from=source.join("fixture");let to=target.join("fixture");
        fs::write(&from,b"source").unwrap();
        let file_expected=security_description(&from).unwrap();
        let from=open_read(&from).unwrap();
        assert!(secure_new_file(&from,&to,"wrong").is_err());
        assert!(!to.exists());
        let mut new=secure_new_file(&from,&to,&file_expected).unwrap();
        new.write_all(b"synthetic payload").unwrap();drop(new);
        assert!(secure_new_file(&from,&to,&file_expected).is_err());
        assert!(secure_new_directory(&source,&target,&expected).is_err());
        assert_eq!(fs::read(to).unwrap(),b"synthetic payload");
    }
}