#![cfg(windows)]
use appnest_core::{selected_content::observe_selected_files,quarantine::quarantine_selected,
    backup_verify::verify_backup,backup_restore::restore_to_new};
use std::fs;

#[test]
fn quarantine_moves_only_selected_and_payload_can_be_recovered(){
    let temp=tempfile::tempdir().unwrap();
    let source=temp.path().join("source");let vault=temp.path().join("vault");let dest=temp.path().join("restore");
    for dir in [&source,&vault,&dest]{fs::create_dir(dir).unwrap();}
    fs::create_dir(source.join("nested")).unwrap();
    let file=source.join("nested/cache.bin");fs::write(&file,b"cache fixture").unwrap();
    fs::write(source.join("keep.txt"),b"keep").unwrap();
    let selected=observe_selected_files(&source,&[file.clone()],"selected",100,20,1024).unwrap();
    let (count,payload)=quarantine_selected(&source,&vault,"q1",101,&selected,20,1024).unwrap();
    assert_eq!(count,1);assert!(!file.exists());
    assert_eq!(fs::read(source.join("keep.txt")).unwrap(),b"keep");
    assert_eq!(fs::read(payload.join("files/nested/cache.bin")).unwrap(),b"cache fixture");
    let audit=payload.parent().unwrap();
    assert_eq!(verify_backup(audit,"payload",20,1024).unwrap().entries,selected.entries);
    let restored=restore_to_new(audit,"payload",&dest,"recovered",20,1024).unwrap();
    assert_eq!(fs::read(restored.join("nested/cache.bin")).unwrap(),b"cache fixture");
}
#[test]
fn outside_paths_internal_audits_and_stale_content_are_protected(){
    let temp=tempfile::tempdir().unwrap();
    let source=temp.path().join("source");let vault=temp.path().join("vault");
    fs::create_dir(&source).unwrap();fs::create_dir(&vault).unwrap();
    let file=source.join("file");fs::write(&file,b"old").unwrap();
    let outside=temp.path().join("outside");fs::write(&outside,b"keep").unwrap();
    assert!(observe_selected_files(&source,&[outside],"out",100,20,1024).is_err());
    let audit=source.join("appnest-conflict-fixture");fs::create_dir(&audit).unwrap();
    let internal=audit.join("original");fs::write(&internal,b"protected").unwrap();
    assert!(observe_selected_files(&source,&[internal],"internal",100,20,1024).is_err());
    assert!(observe_selected_files(&source,&[file.clone(),file.clone()],"dup",100,20,1024).is_err());
    let selected=observe_selected_files(&source,&[file.clone()],"preview",100,20,1024).unwrap();
    fs::write(&file,b"new").unwrap();
    assert!(quarantine_selected(&source,&vault,"stale",101,&selected,20,1024).is_err());
    assert_eq!(fs::read(&file).unwrap(),b"new");assert!(!vault.join("stale").exists());
}

#[test]
fn preview_does_not_authorize_another_root_with_identical_content(){
    let temp=tempfile::tempdir().unwrap();
    let source=temp.path().join("source");let other=temp.path().join("other");let vault=temp.path().join("vault");
    for path in [&source,&other,&vault]{fs::create_dir(path).unwrap();fs::write(path.join("file"),b"same").unwrap();}
    let selected=observe_selected_files(&source,&[source.join("file")],"preview",100,20,1024).unwrap();
    assert!(quarantine_selected(&other,&vault,"wrong",101,&selected,20,1024).is_err());
    assert_eq!(fs::read(other.join("file")).unwrap(),b"same");
    assert!(!vault.join("wrong").exists());
    assert!(appnest_core::quarantine::validate_quarantine_roots(&source,&source).is_err());
    let alias=source.join("alias");fs::hard_link(source.join("file"),&alias).unwrap();
    assert!(observe_selected_files(&source,&[alias],"hard",100,20,1024).is_err());
}