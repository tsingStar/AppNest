#![cfg(windows)]
use appnest_core::{inventory::{App,Report},storage::Store};
use std::fs;

const A:&str="hklm/64/fixture-a";
const B:&str="hkcu/32/fixture-b";
fn report()->Report{
    Report{apps:vec![
        App{name:"Fixture A".into(),publisher:"Fixture publisher".into(),version:"1".into(),location:"".into(),kib:None,sources:vec!["HKLM/64/fixture-a".into()]},
        App{name:"Fixture B".into(),publisher:"Fixture publisher".into(),version:"1".into(),location:"".into(),kib:None,sources:vec!["HKCU/32/fixture-b".into()]},
    ],warnings:vec![]}
}

#[test]
fn verified_app_baseline_persists_and_never_confuses_other_apps_or_versions(){
    let t=tempfile::tempdir().unwrap();
    let source=t.path().join("source");let vault=t.path().join("vault");let db=t.path().join("app.sqlite");
    fs::create_dir(&source).unwrap();fs::create_dir(&vault).unwrap();
    fs::write(source.join("config.ini"),b"initial config").unwrap();
    let r=report();
    let mut s=Store::open_path(&db).unwrap();
    s.attach_managed_root(&r,A,"root-a",&source,1).unwrap();
    assert!(s.capture_app_baseline(&r,B,"root-a",&source,&vault,"foreign",2).is_err());
    assert!(!vault.join("foreign").exists());
    let captured=s.capture_app_baseline(&r,A,"root-a",&source,&vault,"baseline-a",2).unwrap();
    assert_eq!(s.app_baseline_history(A).unwrap().len(),1);
    assert!(s.app_baseline_history(B).unwrap().is_empty());
    assert!(s.capture_app_baseline(&r,A,"root-a",&source,&vault,"baseline-a",3).is_err());
    assert_eq!(fs::read(source.join("config.ini")).unwrap(),b"initial config");
    fs::write(source.join("config.ini"),b"changed config").unwrap();
    drop(s);
    let s=Store::open_path(&db).unwrap();
    assert_eq!(s.app_baseline_history(A).unwrap().len(),1);
    let _=s.verify_app_baseline(&r,A,"baseline-a").unwrap();
    assert_eq!(fs::read(source.join("config.ini")).unwrap(),b"changed config");
    assert_eq!(fs::read(vault.join("baseline-a/files/config.ini")).unwrap(),b"initial config");
    assert!(s.app_baseline_for_app(&r,B,"baseline-a").is_err());
    let mut changed=report();changed.apps[0].version="2".into();
    assert!(s.verify_app_baseline(&changed,A,"baseline-a").is_err());
    changed=report();changed.apps[0].publisher="Changed publisher".into();
    assert!(s.verify_app_baseline(&changed,A,"baseline-a").is_err());
    changed=report();changed.apps[0].name="Reused identity".into();
    assert!(s.verify_app_baseline(&changed,A,"baseline-a").is_err());
    let _=captured;
}

#[test]
fn shared_roots_wrong_path_and_tampered_payload_are_denied(){
    let t=tempfile::tempdir().unwrap();let source=t.path().join("source");let other=t.path().join("other");let vault=t.path().join("vault");
    fs::create_dir(&source).unwrap();fs::create_dir(&other).unwrap();fs::create_dir(&vault).unwrap();
    fs::write(source.join("config"),b"initial").unwrap();
    let r=report();let mut s=Store::open_path(t.path().join("app.sqlite")).unwrap();
    s.attach_managed_root(&r,A,"root-a",&source,1).unwrap();
    assert!(s.capture_app_baseline(&r,A,"root-a",&other,&vault,"wrong",2).is_err());
    assert!(!vault.join("wrong").exists());
    s.capture_app_baseline(&r,A,"root-a",&source,&vault,"baseline",2).unwrap();
    fs::write(vault.join("baseline/files/config"),b"tampered").unwrap();
    assert!(s.verify_app_baseline(&r,A,"baseline").is_err());
    s.attach_managed_root(&r,B,"root-b",&source,3).unwrap();
    assert!(s.app_baseline_for_app(&r,A,"baseline").is_err());
    assert!(s.capture_app_baseline(&r,A,"root-a",&source,&vault,"shared",4).is_err());
    assert!(!vault.join("shared").exists());
    assert_eq!(fs::read(source.join("config")).unwrap(),b"initial");
}


#[test]
fn coherent_replacement_capture_does_not_match_immutable_baseline(){
    use appnest_core::{backup_manifest::{BackupManifest,MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES},backup_verify::verify_backup};
    use sha2::{Digest,Sha256};
    fn sha(bytes:&[u8])->String{Sha256::digest(bytes).iter().map(|b|format!("{b:02x}")).collect()}
    let t=tempfile::tempdir().unwrap();let source=t.path().join("source");let vault=t.path().join("vault");
    fs::create_dir(&source).unwrap();fs::create_dir(&vault).unwrap();
    fs::write(source.join("only"),b"initial").unwrap();
    let r=report();let mut s=Store::open_path(t.path().join("app.sqlite")).unwrap();
    s.attach_managed_root(&r,A,"root-a",&source,1).unwrap();
    s.capture_app_baseline(&r,A,"root-a",&source,&vault,"baseline",2).unwrap();
    let target=vault.join("baseline");
    let metadata=target.join("manifest.json");
    let mut forged:BackupManifest=serde_json::from_slice(&fs::read(&metadata).unwrap()).unwrap();
    let content=b"another verified payload";
    fs::write(target.join("files/only"),content).unwrap();
    forged.entries[0].bytes=content.len() as u64;forged.entries[0].sha256=sha(content);
    let encoded=serde_json::to_vec(&forged).unwrap();
    fs::write(metadata,&encoded).unwrap();fs::write(target.join("complete"),sha(&encoded)).unwrap();
    assert!(verify_backup(&vault,"baseline",MAX_BACKUP_ENTRIES,MAX_BACKUP_BYTES).is_ok());
    assert!(s.verify_app_baseline(&r,A,"baseline").is_err());
    assert_eq!(fs::read(source.join("only")).unwrap(),b"initial");
}


#[test]
fn application_baseline_drives_real_fixture_restore_and_preserves_extra_data(){
    use appnest_core::{restore_preview::preview_original_location,restore_missing::restore_missing,conflict_prepare::prepare_conflicts,conflict_commit::commit_prepared_conflicts};
    use std::path::Path;
    let t=tempfile::tempdir().unwrap();let source=t.path().join("source");let vault=t.path().join("vault");
    fs::create_dir(&source).unwrap();fs::create_dir(&vault).unwrap();
    fs::write(source.join("missing"),b"initial file").unwrap();
    fs::write(source.join("conflict"),b"initial config").unwrap();
    let r=report();let mut s=Store::open_path(t.path().join("app.sqlite")).unwrap();
    s.attach_managed_root(&r,A,"root-a",&source,1).unwrap();
    s.capture_app_baseline(&r,A,"root-a",&source,&vault,"initial",2).unwrap();
    fs::remove_file(source.join("missing")).unwrap(); // explicit fixture only
    fs::write(source.join("conflict"),b"user change").unwrap();
    fs::write(source.join("extra"),b"keep unknown").unwrap();
    let b=s.verify_app_baseline(&r,A,"initial").unwrap();
    let (vault,target)=(Path::new(&b.vault_display),Path::new(&b.root_display));
    let plan=preview_original_location(vault,&b.capture_id,target,"preview",3,20,4096).unwrap();
    assert_eq!(restore_missing(vault,&b.capture_id,target,"missing-op",4,&plan,20,4096).unwrap().0,1);
    s.verify_app_baseline(&r,A,"initial").unwrap();
    let plan=preview_original_location(vault,&b.capture_id,target,"preview2",5,100,4096).unwrap();
    let prepared=prepare_conflicts(vault,&b.capture_id,target,"conflict-op",6,&plan,100,4096).unwrap();
    s.verify_app_baseline(&r,A,"initial").unwrap();
    assert_eq!(commit_prepared_conflicts(prepared,100,4096).unwrap().0,1);
    assert_eq!(fs::read(source.join("missing")).unwrap(),b"initial file");
    assert_eq!(fs::read(source.join("conflict")).unwrap(),b"initial config");
    assert_eq!(fs::read(source.join("extra")).unwrap(),b"keep unknown");
}


#[test]
fn same_path_recreated_directory_is_not_the_approved_original(){
    let t=tempfile::tempdir().unwrap();let source=t.path().join("source");let vault=t.path().join("vault");
    fs::create_dir(&source).unwrap();fs::create_dir(&vault).unwrap();
    fs::write(source.join("file"),b"initial").unwrap();
    let r=report();let mut s=Store::open_path(t.path().join("app.sqlite")).unwrap();
    s.attach_managed_root(&r,A,"root-a",&source,1).unwrap();
    s.capture_app_baseline(&r,A,"root-a",&source,&vault,"initial",2).unwrap();
    fs::rename(&source,t.path().join("retained-source")).unwrap(); // isolated fixture; original retained
    fs::create_dir(&source).unwrap();
    fs::write(source.join("file"),b"different application instance").unwrap();
    assert!(s.verify_app_baseline(&r,A,"initial").is_err());
    assert_eq!(fs::read(source.join("file")).unwrap(),b"different application instance");
    assert_eq!(fs::read(t.path().join("retained-source/file")).unwrap(),b"initial");
}
