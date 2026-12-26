#![cfg(windows)]
use appnest_core::{backup_capture::capture_backup,restore_preview::preview_original_location,restore_missing::restore_missing};
use std::fs;

#[test]
fn missing_only_restore_preserves_conflict_and_extra_with_receipt(){
    let temp=tempfile::tempdir().unwrap();
    let target=temp.path().join("target");let vault=temp.path().join("vault");
    fs::create_dir(&target).unwrap();fs::create_dir(&vault).unwrap();
    fs::write(target.join("missing.txt"),b"old").unwrap();
    fs::write(target.join("changed.txt"),b"old").unwrap();
    capture_backup(&target,&vault,"backup1",100,20,1024).unwrap();
    fs::remove_file(target.join("missing.txt")).unwrap(); // explicit synthetic fixture
    fs::write(target.join("changed.txt"),b"new").unwrap();
    fs::write(target.join("extra.txt"),b"extra").unwrap();
    let expected=preview_original_location(&vault,"backup1",&target,"preview",101,20,1024).unwrap();
    let (count,audit)=restore_missing(&vault,"backup1",&target,"op1",102,&expected,20,1024).unwrap();
    assert_eq!(count,1);
    assert_eq!(fs::read(target.join("missing.txt")).unwrap(),b"old");
    assert_eq!(fs::read(target.join("changed.txt")).unwrap(),b"new");
    assert_eq!(fs::read(target.join("extra.txt")).unwrap(),b"extra");
    assert!(audit.join("receipt.json").is_file());
    assert!(restore_missing(&vault,"backup1",&target,"stale",103,&expected,20,1024).is_err());
    assert!(!target.join("appnest-restore-stale").exists());
}
#[test]
fn new_conflicts_and_empty_directory_at_file_path_fail_before_staging(){
    let temp=tempfile::tempdir().unwrap();
    let target=temp.path().join("target");let vault=temp.path().join("vault");
    fs::create_dir(&target).unwrap();fs::create_dir(&vault).unwrap();
    fs::write(target.join("file"),b"data").unwrap();
    capture_backup(&target,&vault,"backup",100,20,1024).unwrap();
    fs::remove_file(target.join("file")).unwrap();
    let plan=preview_original_location(&vault,"backup",&target,"preview",101,20,1024).unwrap();
    fs::write(target.join("file"),b"other").unwrap();
    assert!(restore_missing(&vault,"backup",&target,"stale",102,&plan,20,1024).is_err());
    assert_eq!(fs::read(target.join("file")).unwrap(),b"other");
    assert!(!target.join("appnest-restore-stale").exists());
    fs::remove_file(target.join("file")).unwrap();
    fs::create_dir(target.join("file")).unwrap();
    let plan=preview_original_location(&vault,"backup",&target,"preview2",103,20,1024).unwrap();
    assert!(restore_missing(&vault,"backup",&target,"directory",104,&plan,20,1024).is_err());
    assert!(target.join("file").is_dir());
    assert!(!target.join("appnest-restore-directory").exists());
}
