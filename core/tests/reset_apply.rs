#![cfg(windows)]
use appnest_core::{backup_capture::capture_backup,restore_preview::preview_original_location,reset_apply::{apply_reset,plan_reset}};
use std::{fs,path::{Path,PathBuf}};
fn fixture()->(tempfile::TempDir,PathBuf,PathBuf){
    let t=tempfile::tempdir().unwrap();let source=t.path().join("source");let vault=t.path().join("vault");
    fs::create_dir(&source).unwrap();fs::create_dir(&vault).unwrap();
    fs::write(source.join("missing.txt"),b"initial missing").unwrap();
    fs::write(source.join("changed.txt"),b"initial changed").unwrap();
    capture_backup(&source,&vault,"initial",1,50,4096).unwrap();
    fs::remove_file(source.join("missing.txt")).unwrap(); // synthetic test only
    fs::write(source.join("changed.txt"),b"current data").unwrap();
    fs::write(source.join("extra.txt"),b"unknown data").unwrap();
    (t,fs::canonicalize(source).unwrap(),fs::canonicalize(vault).unwrap())
}
fn preview(vault:&Path,source:&Path)->Vec<appnest_core::restore_plan::RestoreChange>{
    preview_original_location(vault,"initial",source,"preview",2,20_000,4*1024*1024*1024).unwrap()
}
#[test]
fn combined_restore_keeps_extra_and_original_conflict_audit(){
    let (_t,source,vault)=fixture();
    let expected=preview(&vault,&source);
    let plan=plan_reset(&expected).unwrap();
    assert_eq!(plan.missing,vec!["missing.txt"]);assert_eq!(plan.conflicts,vec!["changed.txt"]);assert_eq!(plan.protected_extra,1);
    let result=apply_reset(&vault,"initial",&source,"reset1",3,&expected,||Ok(())).unwrap();
    assert_eq!(result.status,"verified");assert_eq!(result.restored_missing,1);assert_eq!(result.replaced_conflicts,1);
    assert_eq!(fs::read(source.join("missing.txt")).unwrap(),b"initial missing");
    assert_eq!(fs::read(source.join("changed.txt")).unwrap(),b"initial changed");
    assert_eq!(fs::read(source.join("extra.txt")).unwrap(),b"unknown data");
    assert_eq!(fs::read(Path::new(&result.conflict_audit.unwrap()).join("displaced/changed.txt")).unwrap(),b"current data");
}
#[test]
fn stale_preview_fails_before_any_write(){
    let (_t,source,vault)=fixture();
    let expected=preview(&vault,&source);
    fs::write(source.join("changed.txt"),b"new content").unwrap();
    assert!(apply_reset(&vault,"initial",&source,"stale",3,&expected,||Ok(())).is_err());
    assert!(!source.join("missing.txt").exists());
    assert_eq!(fs::read(source.join("changed.txt")).unwrap(),b"new content");
}
#[test]
fn guard_failure_after_missing_returns_incomplete_and_keeps_conflict_and_extra(){
    let (_t,source,vault)=fixture();
    let expected=preview(&vault,&source);let mut calls=0;
    let result=apply_reset(&vault,"initial",&source,"partial",3,&expected,||{calls+=1;if calls>=3{Err("app identity changed".into())}else{Ok(())}}).unwrap();
    assert_eq!(result.status,"incomplete");assert_eq!(result.restored_missing,1);assert_eq!(result.replaced_conflicts,0);assert!(result.error.is_some());
    assert!(result.missing_audit.is_some());assert!(result.conflict_audit.is_none());
    assert_eq!(fs::read(source.join("missing.txt")).unwrap(),b"initial missing");
    assert_eq!(fs::read(source.join("changed.txt")).unwrap(),b"current data");
    assert_eq!(fs::read(source.join("extra.txt")).unwrap(),b"unknown data");
}
#[test]
fn ambiguous_path_conflict_is_not_plannable(){
    let (_t,source,vault)=fixture();
    fs::create_dir(source.join("missing.txt")).unwrap();
    fs::write(source.join("missing.txt/child"),b"protect").unwrap();
    let expected=preview(&vault,&source);
    assert!(plan_reset(&expected).is_err());
    assert_eq!(fs::read(source.join("missing.txt/child")).unwrap(),b"protect");
}


#[test]
fn named_stream_conflict_fails_before_missing_recovery(){
    let (_t,source,vault)=fixture();
    let stream=source.join("changed.txt:fixture-stream");
    fs::write(&stream,b"protected stream").unwrap(); // synthetic NTFS fixture
    let expected=preview(&vault,&source);
    assert!(apply_reset(&vault,"initial",&source,"stream",3,&expected,||Ok(())).is_err());
    assert!(!source.join("missing.txt").exists());
    assert_eq!(fs::read(&stream).unwrap(),b"protected stream");
    assert_eq!(fs::read(source.join("changed.txt")).unwrap(),b"current data");
}
