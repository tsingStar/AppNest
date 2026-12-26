#![cfg(windows)]
use appnest_core::{migration_tree::observe_migration_tree,migration_prepare::prepare_migration};
use std::fs;

#[test]
fn verified_clone_keeps_source_and_empty_directories_and_refuses_reuse(){
    let temp=tempfile::tempdir().unwrap();
    let source=temp.path().join("source");let vault=temp.path().join("vault");
    fs::create_dir(&source).unwrap();fs::create_dir(&vault).unwrap();
    fs::create_dir(source.join("empty")).unwrap();fs::create_dir(source.join("nested")).unwrap();
    fs::write(source.join("nested/file"),b"synthetic file").unwrap();
    let preview=observe_migration_tree(&source,"preview",10,20,1024).unwrap();
    let prepared=prepare_migration(&source,&vault,"copy",11,&preview,20,1024).unwrap();
    assert_eq!(prepared.file_count(),1);
    assert_eq!(fs::read(prepared.target().join("nested/file")).unwrap(),b"synthetic file");
    assert!(prepared.target().join("empty").is_dir());
    assert!(prepared.audit().join("prepared.json").is_file());
    assert_eq!(fs::read(source.join("nested/file")).unwrap(),b"synthetic file");
    assert!(source.join("empty").is_dir());
    assert!(prepare_migration(&source,&vault,"copy",12,&preview,20,1024).is_err());
}
#[test]
fn changed_source_and_overlapping_root_do_not_create_destination(){
    let temp=tempfile::tempdir().unwrap();
    let source=temp.path().join("source");let vault=temp.path().join("vault");
    fs::create_dir(&source).unwrap();fs::create_dir(&vault).unwrap();
    fs::write(source.join("file"),b"old").unwrap();
    let preview=observe_migration_tree(&source,"preview",10,20,1024).unwrap();
    fs::write(source.join("file"),b"new").unwrap();
    assert!(prepare_migration(&source,&vault,"stale",11,&preview,20,1024).is_err());
    assert!(!vault.join("appnest-migration-stale").exists());
    assert!(prepare_migration(&source,&source,"overlap",12,&preview,20,1024).is_err());
    assert_eq!(fs::read(source.join("file")).unwrap(),b"new");
}