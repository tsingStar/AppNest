use appnest_core::{backup_capture::capture_backup,restore_preview::preview_original_location,restore_plan::RestoreDisposition};
use std::fs;
#[test]
fn preview_reads_explicit_fixture_but_never_changes_it(){
    let temp=tempfile::tempdir().unwrap();
    let target=temp.path().join("target");let vault=temp.path().join("vault");
    fs::create_dir(&target).unwrap();fs::create_dir(&vault).unwrap();
    fs::write(target.join("same"),b"x").unwrap();fs::write(target.join("lost"),b"y").unwrap();
    fs::write(target.join("changed"),b"z").unwrap();
    capture_backup(&target,&vault,"fixture",1,20,100).unwrap();
    fs::remove_file(target.join("lost")).unwrap(); // only test fixture
    fs::write(target.join("changed"),b"q").unwrap();
    fs::write(target.join("extra"),b"n").unwrap();
    let rows=preview_original_location(&vault,"fixture",&target,"preview",2,20,100).unwrap();
    assert_eq!(rows.len(),4);
    let kind=|p:&str|rows.iter().find(|x|x.relative==p).unwrap().disposition.clone();
    assert_eq!(kind("same"),RestoreDisposition::Unchanged);
    assert_eq!(kind("lost"),RestoreDisposition::MissingCandidate);
    assert_eq!(kind("changed"),RestoreDisposition::Conflict);
    assert_eq!(kind("extra"),RestoreDisposition::ExtraProtected);
    assert!(!target.join("lost").exists());
    assert_eq!(fs::read(target.join("changed")).unwrap(),b"q");
    assert_eq!(fs::read(target.join("extra")).unwrap(),b"n");
    assert!(preview_original_location(&vault,"fixture",&vault,"preview",2,20,100).is_err());
    assert!(preview_original_location(&vault,"missing",&target,"preview",2,20,100).is_err());
}
