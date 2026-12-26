//! Conservative storage preflight, not a disk reservation. Free space can
//! change concurrently; writes still handle failures without overwriting data.
use crate::backup_manifest::{BackupManifest,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES};
use std::collections::BTreeSet;
use std::path::Path;

fn required_bytes(manifest:&BackupManifest,system_drive:bool)->Result<u64,String>{
    let bytes=manifest.validate(MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES)?;
    let mut parents=BTreeSet::new();
    for file in &manifest.entries{
        for (i,_) in file.relative.match_indices('/'){parents.insert(&file.relative[..i]);}
    }
    let count=(manifest.entries.len()+parents.len()+4) as u64;
    // Conservative allowance for allocation rounding and manifest/receipt files.
    let reserve=if system_drive{10*1024*1024*1024}else{64*1024*1024};
    bytes.checked_add(count.checked_mul(64*1024).ok_or("backup space overflow")?)
        .and_then(|n|n.checked_add(16*1024*1024))
        .and_then(|n|n.checked_add(reserve))
        .ok_or("backup space overflow".into())
}

/// Windows checks caller-available storage, respecting quotas.
/// https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-getdiskfreespaceexw
#[cfg(windows)]
pub(crate) fn ensure_capacity(root:&Path,manifest:&BackupManifest)->Result<(),String>{
    use std::os::windows::ffi::OsStrExt;
    use std::path::{Component,Prefix};
    #[link(name="kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(directory:*const u16,available:*mut u64,total:*mut u64,free:*mut u64)->i32;
    }
    let letter=match root.components().next(){
        Some(Component::Prefix(p))=>match p.kind(){Prefix::Disk(c)|Prefix::VerbatimDisk(c)=>c,_=>return Err("invalid storage drive".into())},
        _=>return Err("invalid storage drive".into()),
    };
    let system=std::env::var("SystemDrive").ok().and_then(|s|s.as_bytes().first().copied()).unwrap_or(b'C');
    let required=required_bytes(manifest,letter.eq_ignore_ascii_case(&system))?;
    let mut wide:Vec<u16>=root.as_os_str().encode_wide().collect();
    if wide.contains(&0){return Err("invalid storage path".into());}wide.push(0);
    let mut available=0u64;
    // SAFETY: NUL-terminated path and valid u64 output; other outputs are optional NULL.
    let ok=unsafe{GetDiskFreeSpaceExW(wide.as_ptr(),&mut available,std::ptr::null_mut(),std::ptr::null_mut())};
    if ok==0{return Err("cannot determine available backup space".into());}
    if available<required{return Err(format!("not enough storage: needs {} bytes including reserve; available {}",required,available));}
    Ok(())
}
#[cfg(not(windows))]
pub(crate) fn ensure_capacity(_root:&Path,manifest:&BackupManifest)->Result<(),String>{
    // Non-Windows compilation/fixtures only, not a supported AppNest platform.
    required_bytes(manifest,false).map(|_|())
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::backup_manifest::BackupEntry;
    #[test]fn system_drive_reserve_and_overhead_are_accounted(){
        let m=BackupManifest::new("cap".into(),1,"fixture".into(),vec![BackupEntry{
            relative:"abc/file".into(),bytes:1,sha256:"a".repeat(64)}],10,10).unwrap();
        let other=required_bytes(&m,false).unwrap();
        let system=required_bytes(&m,true).unwrap();
        assert!(other>64*1024*1024);
        assert!(system>10*1024*1024*1024);
        assert!(system>other);
    }
}
