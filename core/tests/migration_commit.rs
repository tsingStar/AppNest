#![cfg(windows)]
use appnest_core::{migration_commit::commit_migration,migration_prepare::prepare_migration,migration_tree::observe_migration_tree};
use std::{fs,os::windows::fs::MetadataExt};

#[test]
fn original_path_becomes_verified_junction_with_original_tree_retained(){
    let temp=tempfile::tempdir().unwrap();
    let source=temp.path().join("source");let vault=temp.path().join("vault");
    fs::create_dir(&source).unwrap();fs::create_dir(&vault).unwrap();
    fs::create_dir(source.join("empty")).unwrap();
    fs::write(source.join("file"),b"initial content").unwrap();
    let preview=observe_migration_tree(&source,"preview",1,20,1024).unwrap();
    let prepared=prepare_migration(&source,&vault,"switch",2,&preview,20,1024).unwrap();
    let receipt=commit_migration(&prepared,3,20,1024).unwrap();
    assert_ne!(fs::symlink_metadata(&source).unwrap().file_attributes()&0x400,0);
    assert!(receipt.audit.join("switch-complete.json").is_file());
    fs::write(source.join("file"),b"runtime update").unwrap();
    assert_eq!(fs::read(receipt.target.join("file")).unwrap(),b"runtime update");
    assert_eq!(fs::read(receipt.retained_original.join("file")).unwrap(),b"initial content");
    assert!(receipt.retained_original.join("empty").is_dir());
    assert!(commit_migration(&prepared,4,20,1024).is_err());
    fs::remove_dir(&source).unwrap(); // only the explicitly created synthetic link
    assert!(receipt.target.join("file").is_file());
}
#[test]
fn stale_clone_or_source_never_switches_paths(){
    let temp=tempfile::tempdir().unwrap();
    let source=temp.path().join("source");let vault=temp.path().join("vault");
    fs::create_dir(&source).unwrap();fs::create_dir(&vault).unwrap();
    fs::write(source.join("file"),b"original").unwrap();
    let p=prepare_migration(&source,&vault,"stale",2,&observe_migration_tree(&source,"preview",1,20,1024).unwrap(),20,1024).unwrap();
    fs::write(p.target().join("file"),b"tampered").unwrap();
    assert!(commit_migration(&p,3,20,1024).is_err());
    assert_eq!(fs::read(source.join("file")).unwrap(),b"original");
    assert_eq!(fs::symlink_metadata(&source).unwrap().file_attributes()&0x400,0);
    assert!(!p.audit().join("switch-pending.json").exists());
}