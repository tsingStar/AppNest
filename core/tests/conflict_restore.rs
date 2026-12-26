#![cfg(windows)]
use appnest_core::{backup_capture::capture_backup,restore_preview::preview_original_location,conflict_prepare::prepare_conflicts};
use std::fs;

#[test]
fn prepare_conflict_preserves_existing_content_and_two_verified_copies(){
    let temp=tempfile::tempdir().unwrap();
    let source=temp.path().join("target");let vault=temp.path().join("vault");
    fs::create_dir(&source).unwrap();fs::create_dir(&vault).unwrap();
    fs::write(source.join("conflict.txt"),b"initial").unwrap();
    capture_backup(&source,&vault,"backup",100,30,1024).unwrap();
    fs::write(source.join("conflict.txt"),b"current").unwrap();
    fs::write(source.join("extra.txt"),b"extra").unwrap();
    let expected=preview_original_location(&vault,"backup",&source,"preview",101,30,1024).unwrap();
    let prepared=prepare_conflicts(&vault,"backup",&source,"op1",102,&expected,30,1024).unwrap();
    assert_eq!(prepared.count(),1);
    assert_eq!(fs::read(source.join("conflict.txt")).unwrap(),b"current");
    assert_eq!(fs::read(source.join("extra.txt")).unwrap(),b"extra");
    let audit=prepared.audit_directory();
    assert_eq!(fs::read(audit.join("incoming/conflict.txt")).unwrap(),b"initial");
    assert_eq!(fs::read(audit.join("original_copy/conflict.txt")).unwrap(),b"current");
    assert!(!audit.join("displaced/conflict.txt").exists());
}
#[test]
fn hard_linked_conflict_is_not_prepared(){
    let temp=tempfile::tempdir().unwrap();
    let source=temp.path().join("target");let vault=temp.path().join("vault");
    fs::create_dir(&source).unwrap();fs::create_dir(&vault).unwrap();
    let file=source.join("conflict.txt");fs::write(&file,b"initial").unwrap();
    capture_backup(&source,&vault,"backup",100,30,1024).unwrap();
    fs::write(&file,b"current").unwrap();
    let alias=temp.path().join("alias.txt");
    if fs::hard_link(&file,&alias).is_err(){return;}
    let expected=preview_original_location(&vault,"backup",&source,"preview",101,30,1024).unwrap();
    assert!(prepare_conflicts(&vault,"backup",&source,"hardlink",102,&expected,30,1024).is_err());
    assert_eq!(fs::read(&file).unwrap(),b"current");
    assert_eq!(fs::read(&alias).unwrap(),b"current");
    assert!(!source.join("appnest-conflict-hardlink").exists());
}

#[test]
fn commit_prepared_preserves_original_and_applies_only_exact_conflict(){
    use appnest_core::{conflict_commit::commit_prepared_conflicts,backup_verify::verify_backup};
    let temp=tempfile::tempdir().unwrap();let target=temp.path().join("target");let vault=temp.path().join("vault");
    fs::create_dir(&target).unwrap();fs::create_dir(&vault).unwrap();
    let path=target.join("x.txt");
    fs::write(&path,b"initial").unwrap();
    let m=capture_backup(&target,&vault,"backup",100,30,1024).unwrap();
    fs::write(&path,b"current").unwrap();
    fs::write(target.join("extra.txt"),b"keep").unwrap();
    let expected=preview_original_location(&vault,"backup",&target,"p",101,30,1024).unwrap();
    let prepared=prepare_conflicts(&vault,"backup",&target,"commit",102,&expected,30,1024).unwrap();
    let (count,audit)=commit_prepared_conflicts(prepared,30,1024).unwrap();
    assert_eq!(count,1);
    assert_eq!(fs::read(&path).unwrap(),b"initial");
    assert_eq!(fs::read(audit.join("original_copy/x.txt")).unwrap(),b"current");
    assert_eq!(fs::read(audit.join("displaced/x.txt")).unwrap(),b"current");
    assert_eq!(fs::read(target.join("extra.txt")).unwrap(),b"keep");
    assert!(audit.join("receipt.json").is_file());
    assert_eq!(verify_backup(&vault,"backup",30,1024).unwrap(),m);
}

#[test]
fn conflict_commit_rejects_changed_current_file_before_moving(){
    use appnest_core::conflict_commit::commit_prepared_conflicts;
    let temp=tempfile::tempdir().unwrap();let target=temp.path().join("target");let vault=temp.path().join("vault");
    fs::create_dir(&target).unwrap();fs::create_dir(&vault).unwrap();
    let path=target.join("x.txt");
    fs::write(&path,b"initial").unwrap();
    capture_backup(&target,&vault,"backup",100,30,1024).unwrap();
    fs::write(&path,b"current").unwrap();
    let expected=preview_original_location(&vault,"backup",&target,"p",101,30,1024).unwrap();
    let prepared=prepare_conflicts(&vault,"backup",&target,"stale",102,&expected,30,1024).unwrap();
    let audit=prepared.audit_directory().to_owned();
    fs::write(&path,b"new edit").unwrap();
    assert!(commit_prepared_conflicts(prepared,30,1024).is_err());
    assert_eq!(fs::read(&path).unwrap(),b"new edit");
    assert_eq!(fs::read(audit.join("original_copy/x.txt")).unwrap(),b"current");
    assert!(!audit.join("displaced/x.txt").exists());
    assert!(!audit.join("receipt.json").exists());
}
