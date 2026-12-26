//! Same-volume directory rename; never replaces a target or copies across drives.
#![cfg(windows)]
use crate::{backup_io::disjoint_roots,backup_manifest::validate_backup_relative,junction::verify_junction,monitor::validate_scan_root};
use std::{fs,io::ErrorKind,os::windows::ffi::OsStrExt,path::{Path,PathBuf}};

fn child(path:&Path)->Result<PathBuf,String>{
    if !path.is_absolute(){return Err("directory move requires an absolute path".into());}
    let parent=validate_scan_root(path.parent().ok_or("missing directory parent")?)?;
    let name=path.file_name().and_then(|n|n.to_str()).ok_or("invalid directory name")?;
    validate_backup_relative(name)?;
    Ok(parent.join(name))
}

/// The caller must explicitly authorize both names; a link can only be moved
/// when its exact independently chosen physical target has been verified.
pub(crate) fn move_directory_no_replace(source:&Path,target:&Path,junction_target:Option<&Path>)->Result<(),String>{
    let source=child(source)?;let target=child(target)?;
    disjoint_roots(&source,&target)?;
    let check_source=||->Result<(),String>{
        if let Some(expected)=junction_target{verify_junction(&source,expected)}
        else{validate_scan_root(&source).map(|_|())}
    };
    check_source()?;
    match fs::symlink_metadata(&target){
        Err(e) if e.kind()==ErrorKind::NotFound=>{},
        Ok(_)=>return Err("directory move destination already exists".into()),
        Err(e)=>return Err(e.to_string()),
    }
    let wide=|p:&Path|->Result<Vec<u16>,String>{
        let mut chars:Vec<u16>=p.as_os_str().encode_wide().collect();
        if chars.contains(&0){return Err("invalid directory path".into());}
        chars.push(0);Ok(chars)
    };
    let from=wide(&source)?;let to=wide(&target)?;
    check_source()?;child(&target)?;
    #[link(name="kernel32")]
    extern "system"{fn MoveFileExW(from:*const u16,to:*const u16,flags:u32)->i32;}
    // No replace, no cross-volume copy; source may be a verified junction.
    // As with other path APIs, hostile concurrent parent replacement is not excluded.
    if unsafe{MoveFileExW(from.as_ptr(),to.as_ptr(),8)}==0{
        return Err(std::io::Error::last_os_error().to_string());
    }
    let checked=if let Some(expected)=junction_target{verify_junction(&target,expected)}
        else{validate_scan_root(&target).map(|_|())};
    checked.map_err(|e|format!("directory moved but verification failed: {e}; inspect {}",target.display()))
}

#[cfg(test)]
mod tests{
    use super::*;
    use crate::junction::create_junction;
    #[test]
    fn physical_directory_move_does_not_replace_existing_destination(){
        let t=tempfile::tempdir().unwrap();
        let from=t.path().join("from");let to=t.path().join("to");let occupied=t.path().join("occupied");
        fs::create_dir(&from).unwrap();fs::create_dir(&occupied).unwrap();
        fs::write(from.join("fixture"),b"synthetic").unwrap();
        assert!(move_directory_no_replace(&from,&occupied,None).is_err());
        move_directory_no_replace(&from,&to,None).unwrap();
        assert!(!from.exists());assert_eq!(fs::read(to.join("fixture")).unwrap(),b"synthetic");
        assert!(occupied.is_dir());
    }
    #[test]
    fn only_exact_verified_junction_can_be_moved_as_a_link(){
        let t=tempfile::tempdir().unwrap();
        let target=t.path().join("target");let other=t.path().join("other");let link=t.path().join("stage");let final_link=t.path().join("final");
        fs::create_dir(&target).unwrap();fs::create_dir(&other).unwrap();
        create_junction(&link,&target).unwrap();
        assert!(move_directory_no_replace(&link,&final_link,None).is_err());
        assert!(move_directory_no_replace(&link,&final_link,Some(&other)).is_err());
        move_directory_no_replace(&link,&final_link,Some(&target)).unwrap();
        assert!(!link.exists());verify_junction(&final_link,&target).unwrap();
        fs::remove_dir(&final_link).unwrap();assert!(target.is_dir());
    }
}