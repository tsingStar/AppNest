use crate::junction::{create_junction,verify_junction};
use std::{fs,os::windows::fs::MetadataExt};

#[test]
fn native_junction_links_only_to_the_explicit_fixture_target(){
    let temp=tempfile::tempdir().unwrap();
    let target=temp.path().join("target");
    let other=temp.path().join("other");
    let link=temp.path().join("link");
    fs::create_dir(&target).unwrap();fs::create_dir(&other).unwrap();
    fs::write(target.join("fixture.txt"),b"synthetic").unwrap();
    create_junction(&link,&target).unwrap();
    assert_ne!(fs::symlink_metadata(&link).unwrap().file_attributes()&0x400,0);
    verify_junction(&link,&target).unwrap();
    assert!(verify_junction(&link,&other).is_err());
    assert!(create_junction(&link,&other).is_err());
    assert_eq!(fs::read(link.join("fixture.txt")).unwrap(),b"synthetic");
    fs::write(link.join("new.txt"),b"through fixture link").unwrap();
    assert_eq!(fs::read(target.join("new.txt")).unwrap(),b"through fixture link");
    // Remove only the synthetic link, not the target tree.
    fs::remove_dir(&link).unwrap();
    assert_eq!(fs::read(target.join("fixture.txt")).unwrap(),b"synthetic");
}

#[test]
fn refuses_existing_real_directory_overlaps_and_missing_target(){
    let temp=tempfile::tempdir().unwrap();
    let existing=temp.path().join("existing");let target=temp.path().join("target");
    fs::create_dir(&existing).unwrap();fs::create_dir(&target).unwrap();
    fs::write(existing.join("keep"),b"keep").unwrap();
    assert!(create_junction(&existing,&target).is_err());
    assert_eq!(fs::read(existing.join("keep")).unwrap(),b"keep");
    assert!(verify_junction(&existing,&target).is_err());
    let nested=target.join("loop");
    assert!(create_junction(&nested,&target).is_err());
    assert!(!nested.exists());
    assert!(create_junction(&temp.path().join("missing-link"),&temp.path().join("missing-target")).is_err());
    assert!(!temp.path().join("missing-link").exists());
}