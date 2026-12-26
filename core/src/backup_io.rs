//! Internal backup file primitives. Never overwrite; a failed copy is incomplete.
//! Parent-path checks are not a security boundary against concurrent renames.
use crate::backup_manifest::{validate_backup_relative, BackupEntry, MAX_BACKUP_BYTES};
use crate::monitor::validate_scan_root;
use sha2::{Digest,Sha256};
use std::fs::{self,File,Metadata,OpenOptions};
use std::io::{Read,Write,Seek,SeekFrom};
use std::path::{Path,PathBuf};
use std::time::SystemTime;

pub(crate) fn disjoint_roots(a:&Path,b:&Path)->Result<(),String>{
    #[cfg(windows)]
    let (a,b)=(PathBuf::from(a.to_str().ok_or("non-Unicode root")?.to_lowercase()),
               PathBuf::from(b.to_str().ok_or("non-Unicode root")?.to_lowercase()));
    if a.starts_with(&b)||b.starts_with(&a){return Err("backup roots overlap".into());}
    Ok(())
}

fn regular(m:&Metadata)->bool{
    if !m.is_file()||m.file_type().is_symlink(){return false;}
    #[cfg(windows)] {
        use std::os::windows::fs::MetadataExt;
        if m.file_attributes()&0x400!=0{return false;}
    }
    true
}

pub(crate) fn checked_file_path(root:&Path,relative:&str)->Result<PathBuf,String>{
    validate_backup_relative(relative)?;
    let mut path=root.to_owned();
    for part in relative.split('/') {path.push(part);}
    let parent=validate_scan_root(path.parent().ok_or("missing parent")?)?;
    if !parent.starts_with(root){return Err("backup path outside selected root".into());}
    Ok(parent.join(path.file_name().ok_or("missing filename")?))
}

/// Verify the opened Windows handle resolves to the exact expected canonical path
/// before reading/writing. This does not prevent an empty file creation in a
/// substituted parent; create_new is never an overwrite. Microsoft fileapi docs:
/// https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-getfinalpathnamebyhandlew
#[cfg(windows)]
pub(crate) fn verify_handle_path(file:&File,expected:&Path)->Result<(),String>{
    use std::os::windows::{io::AsRawHandle,ffi::OsStringExt};
    #[link(name="kernel32")]
    extern "system" {
        fn GetFinalPathNameByHandleW(file:*mut std::ffi::c_void,path:*mut u16,len:u32,flags:u32)->u32;
    }
    let mut buffer=vec![0u16;32768];
    // SAFETY: valid open handle, writable buffer of the supplied length; flags 0 = normalized DOS path.
    let n=unsafe{GetFinalPathNameByHandleW(file.as_raw_handle(),buffer.as_mut_ptr(),buffer.len() as u32,0)} as usize;
    if n==0||n>=buffer.len(){return Err("cannot verify backup handle path".into());}
    let actual=PathBuf::from(std::ffi::OsString::from_wide(&buffer[..n]));
    if actual!=expected{return Err("backup handle path changed".into());}
    Ok(())
}
#[cfg(not(windows))]
pub(crate) fn verify_handle_path(_file:&File,expected:&Path)->Result<(),String>{
    // Non-Windows builds are test-only; no Windows opened-handle guarantee.
    if fs::canonicalize(expected).map_err(|e|e.to_string())?!=expected{return Err("backup path changed".into());}
    Ok(())
}

pub(crate) fn open_read(path:&Path)->Result<File,String>{
    let meta=fs::symlink_metadata(path).map_err(|e|e.to_string())?;
    if !regular(&meta){return Err("backup source is not a regular file".into());}
    let mut opts=OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]{
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(1).custom_flags(0x00200000);
    }
    let file=opts.open(path).map_err(|e|e.to_string())?;
    if !regular(&file.metadata().map_err(|e|e.to_string())?){return Err("backup handle is not a regular file".into());}
    verify_handle_path(&file,path)?;
    Ok(file)
}
pub(crate) fn open_new(path:&Path)->Result<File,String>{
    let mut opts=OpenOptions::new();
    opts.read(true).write(true).create_new(true);
    #[cfg(windows)]{
        use std::os::windows::fs::OpenOptionsExt;
        opts.share_mode(0).custom_flags(0x00200000);
    }
    let file=opts.open(path).map_err(|e|e.to_string())?;
    if !regular(&file.metadata().map_err(|e|e.to_string())?){return Err("destination handle is not a regular file".into());}
    verify_handle_path(&file,path)?;
    Ok(file)
}

pub(crate) fn hash_reader(reader:&mut impl Read,limit:u64)->Result<(u64,String),String>{
    let mut digest=Sha256::new();
    let mut total=0u64;
    let mut buffer=[0u8;64*1024];
    loop{
        let n=reader.read(&mut buffer).map_err(|e|e.to_string())?;
        if n==0{break;}
        total=total.checked_add(n as u64).ok_or("backup byte overflow")?;
        if total>limit{return Err("backup file exceeds known size".into());}
        digest.update(&buffer[..n]);
    }
    Ok((total,hex(digest.finalize().as_slice())))
}
pub(crate) fn hex(bytes:&[u8])->String{bytes.iter().map(|b|format!("{b:02x}")).collect()}

pub(crate) fn copy_verified(source_root:&Path,dest_root:&Path,relative:&str,
    expected_bytes:u64,expected_modified:Option<SystemTime>)->Result<BackupEntry,String>{
    copy_verified_impl(source_root,dest_root,relative,expected_bytes,expected_modified,false)
}

/// Exception for copying a single preselected existing conflict into the exact
/// newly created audit/original_copy subtree of its source root. Never traverse
/// or copy the audit tree itself; all normal backups still enforce disjoint roots.
pub(crate) fn copy_verified_into_conflict_stage(source_root:&Path,dest_root:&Path,relative:&str,
    expected_bytes:u64,expected_modified:Option<SystemTime>)->Result<BackupEntry,String>{
    copy_verified_impl(source_root,dest_root,relative,expected_bytes,expected_modified,true)
}

fn copy_verified_impl(source_root:&Path,dest_root:&Path,relative:&str,
    expected_bytes:u64,expected_modified:Option<SystemTime>,conflict_stage:bool)->Result<BackupEntry,String>{
    if expected_bytes>MAX_BACKUP_BYTES{return Err("backup file cap exceeded".into());}
    let modified=expected_modified.ok_or("missing source modification time")?;
    let source_root=validate_scan_root(source_root)?;
    let dest_root=validate_scan_root(dest_root)?;
    if conflict_stage{
        validate_backup_relative(relative)?;
        let parent=dest_root.parent().ok_or("missing audit parent")?;
        let audit=parent.file_name().and_then(|n|n.to_str()).ok_or("invalid audit name")?;
        let first=relative.split('/').next().ok_or("missing source relative path")?;
        if dest_root.file_name().and_then(|n|n.to_str())!=Some("original_copy") ||
            parent.parent()!=Some(source_root.as_path()) ||
            !audit.starts_with("appnest-conflict-") || first.to_lowercase()==audit.to_lowercase() {
            return Err("invalid nested conflict backup staging root".into());
        }
    }else{
        disjoint_roots(&source_root,&dest_root)?;
    }
    let source=checked_file_path(&source_root,relative)?;
    let target=checked_file_path(&dest_root,relative)?;
    let mut input=open_read(&source)?;
    let stable=|m:&Metadata|regular(m)&&m.len()==expected_bytes&&m.modified().ok()==Some(modified);
    if !stable(&input.metadata().map_err(|e|e.to_string())?){return Err("source metadata changed before backup".into());}
    let mut output=open_new(&target)?;
    let mut total=0u64;
    let mut digest=Sha256::new();
    let mut buffer=[0u8;64*1024];
    loop{
        let n=input.read(&mut buffer).map_err(|e|e.to_string())?;
        if n==0{break;}
        total=total.checked_add(n as u64).ok_or("backup byte overflow")?;
        if total>expected_bytes{return Err("source grew during backup".into());}
        output.write_all(&buffer[..n]).map_err(|e|e.to_string())?;
        digest.update(&buffer[..n]);
    }
    if total!=expected_bytes || !stable(&input.metadata().map_err(|e|e.to_string())?) ||
        !stable(&fs::symlink_metadata(&source).map_err(|e|e.to_string())?){return Err("source changed during backup".into());}
    verify_handle_path(&input,&source)?;
    verify_handle_path(&output,&target)?;
    output.sync_all().map_err(|e|e.to_string())?;
    output.seek(SeekFrom::Start(0)).map_err(|e|e.to_string())?;
    let expected_hash=hex(digest.finalize().as_slice());
    let (bytes,sha256)=hash_reader(&mut output,expected_bytes)?;
    if bytes!=expected_bytes||sha256!=expected_hash{return Err("backup verification mismatch".into());}
    Ok(BackupEntry{relative:relative.into(),bytes,sha256})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn source_mismatch_and_existing_destination_never_overwrite(){
        let temp=tempfile::tempdir().unwrap();
        let source=temp.path().join("source");
        let dest=temp.path().join("dest");
        fs::create_dir(&source).unwrap();fs::create_dir(&dest).unwrap();
        fs::write(source.join("data.txt"),b"fixture").unwrap();
        let time=fs::metadata(source.join("data.txt")).unwrap().modified().unwrap();
        assert!(copy_verified(&source,&dest,"data.txt",99,Some(time)).is_err());
        assert!(!dest.join("data.txt").exists());
        fs::write(dest.join("data.txt"),b"keep").unwrap();
        assert!(copy_verified(&source,&dest,"data.txt",7,Some(time)).is_err());
        assert_eq!(fs::read(dest.join("data.txt")).unwrap(),b"keep");
        assert_eq!(fs::read(source.join("data.txt")).unwrap(),b"fixture");
    }
    #[test]
    fn nested_stage_exception_is_narrow(){
        let temp=tempfile::tempdir().unwrap();
        let source=temp.path().join("source");
        fs::create_dir(&source).unwrap();
        fs::write(source.join("data"),b"x").unwrap();
        let modified=fs::metadata(source.join("data")).unwrap().modified().unwrap();
        let arbitrary=source.join("other");fs::create_dir(&arbitrary).unwrap();
        assert!(copy_verified_into_conflict_stage(&source,&arbitrary,"data",1,Some(modified)).is_err());
        let audit=source.join("appnest-conflict-test");fs::create_dir(&audit).unwrap();
        let originals=audit.join("original_copy");fs::create_dir(&originals).unwrap();
        assert!(copy_verified(&source,&originals,"data",1,Some(modified)).is_err());
        fs::write(audit.join("inside"),b"x").unwrap();
        assert!(copy_verified_into_conflict_stage(&source,&originals,"appnest-conflict-test/inside",1,Some(modified)).is_err());
        assert!(!originals.join("data").exists());
    }
}
