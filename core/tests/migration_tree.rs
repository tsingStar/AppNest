#![cfg(windows)]
use appnest_core::migration_tree::{observe_migration_tree,validate_migration_source};
use std::{fs,path::PathBuf};

#[test]
fn preserves_empty_directory_shape_and_actual_content_fingerprints(){
    let temp=tempfile::tempdir().unwrap();
    let source=temp.path().join("source");let other=temp.path().join("other");
    for root in [&source,&other]{
        fs::create_dir(root).unwrap();
        fs::create_dir(root.join("nested")).unwrap();
        fs::write(root.join("nested/data.bin"),b"test").unwrap();
    }
    fs::create_dir(source.join("empty")).unwrap();
    assert!(validate_migration_source(&source).is_ok());
    let a=observe_migration_tree(&source,"source",100,20,1024).unwrap();
    let b=observe_migration_tree(&other,"other",101,20,1024).unwrap();
    assert_eq!(a.directories,["empty","nested"]);
    assert!(!a.same_contents(&b));
    fs::create_dir(other.join("empty")).unwrap();
    let c=observe_migration_tree(&other,"other",102,20,1024).unwrap();
    assert!(a.same_contents(&c));
    fs::write(other.join("nested/data.bin"),b"fake").unwrap();
    assert!(!a.same_contents(&observe_migration_tree(&other,"other",103,20,1024).unwrap()));
    assert_eq!(fs::read(source.join("nested/data.bin")).unwrap(),b"test");
}
#[test]
fn protects_named_stream_hardlinks_and_broad_internal_scopes(){
    let temp=tempfile::tempdir().unwrap();
    let source=temp.path().join("source");fs::create_dir(&source).unwrap();
    let file=source.join("data");fs::write(&file,b"x").unwrap();
    let stream=PathBuf::from(format!("{}:unmanaged",file.display()));
    fs::write(&stream,b"private fixture").unwrap();
    assert!(observe_migration_tree(&source,"ads",1,20,1024).unwrap_err().contains("data stream"));
    assert_eq!(fs::read(&stream).unwrap(),b"private fixture");
    fs::remove_file(&stream).unwrap();
    fs::hard_link(&file,source.join("alias")).unwrap();
    assert!(observe_migration_tree(&source,"hard",2,20,1024).unwrap_err().contains("hard links"));
    assert_eq!(fs::read(&file).unwrap(),b"x");
    let internal=temp.path().join("appnest-migration-fixture");
    fs::create_dir(&internal).unwrap();
    assert!(validate_migration_source(&internal).is_err());
}