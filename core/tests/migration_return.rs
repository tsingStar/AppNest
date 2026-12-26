#![cfg(windows)]
use appnest_core::{migration_commit::commit_migration,migration_prepare::prepare_migration,
    migration_return::{return_original_candidate,load_committed_migration,preview_return,prepare_return,commit_return},
    migration_tree::observe_migration_tree};
use std::{fs,os::windows::fs::MetadataExt};

#[test]
fn return_uses_latest_live_data_not_initial_retained_copy(){
    let temp=tempfile::tempdir().unwrap();
    let source=temp.path().join("source");let vault=temp.path().join("vault");
    fs::create_dir(&source).unwrap();fs::create_dir(&vault).unwrap();
    fs::write(source.join("file"),b"initial data").unwrap();
    let p=prepare_migration(&source,&vault,"migrate",2,&observe_migration_tree(&source,"preview",1,30,1024).unwrap(),30,1024).unwrap();
    let receipt=commit_migration(&p,3,30,1024).unwrap();
    assert!(load_committed_migration(&temp.path().join("wrong"),&receipt.audit).is_err());
    assert_eq!(return_original_candidate(&receipt.audit,temp.path()).unwrap(),receipt.original);
    assert!(return_original_candidate(&receipt.audit,&vault).is_err());
    fs::write(source.join("file"),b"new live data").unwrap();
    fs::create_dir(source.join("new-empty")).unwrap();
    fs::write(source.join("runtime"),b"runtime").unwrap();
    let committed=load_committed_migration(&source,&receipt.audit).unwrap();
    let preview=preview_return(&committed,"returnpreview",4,30,1024).unwrap();
    let prepared=prepare_return(committed,"back",5,&preview,30,1024).unwrap();
    let restored=commit_return(&prepared,6,30,1024).unwrap();
    assert_eq!(fs::symlink_metadata(&restored).unwrap().file_attributes()&0x400,0);
    assert_eq!(fs::read(restored.join("file")).unwrap(),b"new live data");
    assert_eq!(fs::read(restored.join("runtime")).unwrap(),b"runtime");
    assert!(restored.join("new-empty").is_dir());
    assert_eq!(fs::read(receipt.target.join("file")).unwrap(),b"new live data");
    assert_eq!(fs::read(receipt.retained_original.join("file")).unwrap(),b"initial data");
    assert!(prepared.audit().join("return-complete.json").exists());
    assert!(load_committed_migration(&source,&receipt.audit).is_err());
    fs::remove_dir(temp.path().join("appnest-return-link-back")).unwrap();
}
#[test]
fn stale_live_data_and_tampered_receipt_refuse_return_switch(){
    let temp=tempfile::tempdir().unwrap();
    let source=temp.path().join("source");let vault=temp.path().join("vault");
    fs::create_dir(&source).unwrap();fs::create_dir(&vault).unwrap();
    fs::write(source.join("file"),b"fixture").unwrap();
    let p=prepare_migration(&source,&vault,"migrate",2,&observe_migration_tree(&source,"preview",1,30,1024).unwrap(),30,1024).unwrap();
    let receipt=commit_migration(&p,3,30,1024).unwrap();
    let c=load_committed_migration(&source,&receipt.audit).unwrap();
    let preview=preview_return(&c,"returnpreview",4,30,1024).unwrap();
    let prepared=prepare_return(c,"back",5,&preview,30,1024).unwrap();
    fs::write(source.join("file"),b"changed").unwrap();
    assert!(commit_return(&prepared,6,30,1024).is_err());
    assert!(!prepared.audit().join("return-pending.json").exists());
    fs::write(receipt.audit.join("switch-complete.json"),b"{}").unwrap();
    assert!(load_committed_migration(&source,&receipt.audit).is_err());
    assert_eq!(fs::read(source.join("file")).unwrap(),b"changed");
    fs::remove_dir(&source).unwrap();
}