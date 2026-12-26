#![cfg(windows)]
use appnest_core::{inventory::{App,Report},storage::Store};
use std::fs;

fn report()->Report{
    Report{apps:vec![
        App{name:"App A".into(),publisher:"Fixture".into(),version:"1".into(),location:"".into(),kib:None,sources:vec!["HKLM/64/app-a".into()]},
        App{name:"App B".into(),publisher:"Fixture".into(),version:"1".into(),location:"".into(),kib:None,sources:vec!["HKCU/32/app-b".into()]},
    ],warnings:Vec::new()}
}
#[test]
fn managed_root_observation_is_durable_and_keeps_unknown_shared_data(){
    let temp=tempfile::tempdir().unwrap();
    let root=temp.path().join("root");let nested=root.join("nested");let other=temp.path().join("root-other");
    fs::create_dir(&root).unwrap();fs::create_dir(&nested).unwrap();fs::create_dir(&other).unwrap();
    fs::write(root.join("existing"),b"initial").unwrap();
    let db=temp.path().join("managed.sqlite");
    let mut s=Store::open_path(&db).unwrap();
    let report=report();let a=report.apps[0].registration_id().unwrap();let b=report.apps[1].registration_id().unwrap();
    assert!(s.attach_managed_root(&report,&a,"a-root",&root,10).is_ok());
    assert!(s.attach_managed_root(&report,&a,"a-nested",&nested,11).is_err());
    assert!(s.attach_managed_root(&report,&b,"b-root",&nested,11).unwrap().shared);
    assert!(!s.attach_managed_root(&report,&a,"a-other",&other,11).unwrap().shared);
    assert!(s.managed_root("a-root").unwrap().shared);
    let baseline=s.capture_managed_root("a-root",&root,12,20).unwrap();
    assert_eq!(baseline.files,1);assert_eq!(baseline.baseline.created,0);
    fs::write(root.join("existing"),b"changed data").unwrap();
    fs::write(root.join("runtime"),b"new").unwrap();
    let second=s.capture_managed_root("a-root",&root,13,20).unwrap();
    assert_eq!(second.baseline.created,1);assert_eq!(second.baseline.changed,1);
    assert_eq!(second.previous.created,1);
    assert_eq!(second.scans,2);
    assert!(s.capture_managed_root("a-root",&other,14,20).is_err());
    assert!(s.capture_managed_root("a-root",&root,11,20).is_err());
    fs::remove_file(root.join("runtime")).unwrap(); // synthetic only
    let third=s.capture_managed_root("a-root",&root,15,20).unwrap();
    assert_eq!(third.baseline.created,0);assert_eq!(third.baseline.changed,1);assert_eq!(third.previous.missing,1);
    drop(s);
    let s=Store::open_path(&db).unwrap();let rows=s.managed_root_summaries().unwrap();
    let row=rows.iter().find(|r|r.root.id=="a-root").unwrap();
    assert_eq!(row.scans,3);assert_eq!(row.last_unix,Some(15));assert!(row.root.shared);
    let a_rows=s.managed_root_summaries_for(&a).unwrap();
    assert_eq!(a_rows.len(),2);
    let a_root=a_rows.iter().find(|r|r.root.id=="a-root").unwrap();
    let a_other=a_rows.iter().find(|r|r.root.id=="a-other").unwrap();
    assert_eq!(a_root.scans,3);assert_eq!(a_root.last_unix,Some(15));assert!(a_root.root.shared);
    assert!(a_root.examples.is_empty());
    assert_eq!(a_other.scans,0);assert_eq!(a_other.last_unix,None);assert!(!a_other.root.shared);
    assert!(a_other.examples.is_empty());
    let b_rows=s.managed_root_summaries_for(&b).unwrap();
    assert_eq!(b_rows.len(),1);
    assert_eq!(b_rows[0].root.id,"b-root");assert_eq!(b_rows[0].scans,0);
    assert_eq!(b_rows[0].last_unix,None);assert!(b_rows[0].root.shared);assert!(b_rows[0].examples.is_empty());
    assert!(s.managed_root_summaries_for("unknown").unwrap().is_empty());
    assert_eq!(s.managed_root_summaries_for(&a).unwrap().iter().filter(|r|r.root.id=="a-root").next().unwrap().scans,3);
    assert_eq!(fs::read(root.join("existing")).unwrap(),b"changed data");
}
#[test]
fn linked_application_observations_follow_only_confirmed_migration_audit(){
    use appnest_core::{migration_tree::observe_migration_tree,migration_prepare::prepare_migration,migration_commit::commit_migration,
        migration_return::{load_committed_migration,preview_return,prepare_return,commit_return}};
    let temp=tempfile::tempdir().unwrap();
    let root=temp.path().join("source");let vault=temp.path().join("vault");
    fs::create_dir(&root).unwrap();fs::create_dir(&vault).unwrap();
    fs::write(root.join("file"),b"initial").unwrap();
    let mut store=Store::open_path(temp.path().join("managed.sqlite")).unwrap();
    let report=report();let a=report.apps[0].registration_id().unwrap();
    store.attach_managed_root(&report,&a,"bound",&root,1).unwrap();
    store.capture_managed_root("bound",&root,2,30).unwrap();
    let e=observe_migration_tree(&root,"preview",3,30,1024).unwrap();
    let p=prepare_migration(&root,&vault,"move",4,&e,30,1024).unwrap();
    let receipt=commit_migration(&p,5,30,1024).unwrap();
    fs::write(root.join("file"),b"new live content").unwrap();
    fs::write(root.join("runtime"),b"new").unwrap();
    assert!(store.capture_managed_root("bound",&root,6,30).is_err());
    assert!(store.capture_migrated_managed_root("bound",&vault,6,30).is_err());
    let observed=store.capture_migrated_managed_root("bound",&receipt.audit,7,30).unwrap();
    assert_eq!(observed.actual_root.as_deref(),receipt.target.to_str());
    assert_eq!(observed.baseline.created,1);assert_eq!(observed.baseline.changed,1);
    assert_eq!(observed.scans,2);
    let c=load_committed_migration(&root,&receipt.audit).unwrap();
    let preview=preview_return(&c,"return",8,30,1024).unwrap();
    let returning=prepare_return(c,"back",9,&preview,30,1024).unwrap();
    commit_return(&returning,10,30,1024).unwrap();
    let normal=store.capture_managed_root("bound",&root,11,30).unwrap();
    assert!(normal.actual_root.is_none());
    assert_eq!(normal.baseline.created,1);assert_eq!(normal.baseline.changed,1);
    assert_eq!(normal.previous.created,0);assert_eq!(normal.previous.changed,0);
    fs::remove_dir(temp.path().join("appnest-return-link-back")).unwrap();
}